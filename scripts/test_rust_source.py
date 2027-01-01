"""Regression checks for the Rust files read by the CI scripts."""

import tempfile
import unittest
from pathlib import Path

from rust_source import production_source


class SourceTest(unittest.TestCase):
    def test_only_inline_test_modules_are_omitted(self):
        source = """#[cfg(test)]
mod testing;
#[cfg(test)]
fn helper() {}
fn first() {}
#[cfg(test)]
// Numbers are exact.
#[allow(clippy::float_cmp)]
mod tests {
    fn test() {
        tracing::warn!("test_event");
    }
}
fn second() {
    tracing::warn!("real_event");
}
#[cfg(test)]
mod more_tests {
    fn another_test() {}
}
"""
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "example.rs"
            path.write_text(source)
            counted = production_source(path)
            events = production_source(path, keep_lines=True)
        self.assertEqual(len(counted.splitlines()), 8)
        for text in [counted, events]:
            self.assertIn("fn first()", text)
            self.assertIn("real_event", text)
            self.assertNotIn("test_event", text)
            self.assertNotIn("another_test", text)
        self.assertEqual(events.splitlines()[14], source.splitlines()[14])


if __name__ == "__main__":
    unittest.main()

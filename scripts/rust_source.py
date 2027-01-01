"""Source inspected by the size and diagnostics checks."""

import re

# rustfmt puts the closing brace of a top-level module in column one.
# Only omit recognised inline test modules. A test helper, an external
# module or an unfamiliar layout must never hide the rest of the file.
TEST_MODULE = re.compile(
    r"^#\[cfg\(test\)\]\n"
    r"(?:(?://|#\[)[^\n]*\n)*"
    r"mod \w+ \{\n.*?^\}\n?",
    re.MULTILINE | re.DOTALL,
)


def production_source(path, *, keep_lines=False):
    """Leave line numbers intact for diagnostics, omit test lines for sizes."""
    text = path.read_text(encoding="utf-8")
    if keep_lines:
        return TEST_MODULE.sub(lambda m: "\n" * m[0].count("\n"), text)
    return TEST_MODULE.sub("", text)

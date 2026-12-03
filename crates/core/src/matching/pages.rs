//! The page check: the first page cited against the work's, and a last page
//! that differs reported beside it.

use super::{Agreement, FieldCheck};
use crate::id::is_digits;
use crate::publication::{Locator, first_page, other_end, same_page};

/// Whether the cited first page is the work's. A record's page with a part
/// number ("698.1", BMJ's) is the page cited as "698"; a supplement's mark
/// may come either side of the number ("53ii" for "ii53": `same_page`).
pub(super) fn first(located: &Locator, record: Option<&str>) -> FieldCheck {
    let record_page =
        record
            .map(first_page)
            .map(|p| match (p.split_once('.'), located.page.as_deref()) {
                (Some((page, part)), Some(cited)) if is_digits(part) && !cited.contains('.') => {
                    page
                }
                _ => p,
            });
    match (located.page.as_deref(), record_page) {
        (Some(c), Some(a)) if !c.trim().is_empty() && !a.trim().is_empty() => {
            FieldCheck::exact(same_page(c, a))
        }
        _ => FieldCheck::UNKNOWN,
    }
}

/// The first page's check as reported: `Partial` where it agrees but the
/// cited range ends on another page than the work's ("436-450" for
/// "436-444"; [`other_end`]). Its score stays the first page's, and
/// nothing is decided by it: indexes often differ by a trailing page
/// (a discussion, a quiz, a blank), and so do correct citations.
pub(super) fn reported(check: FieldCheck, cited: Option<&str>, record: Option<&str>) -> FieldCheck {
    let ends_elsewhere = cited.zip(record).and_then(|(c, r)| other_end(c, r));
    if check.agreement == Agreement::Match && ends_elsewhere.is_some() {
        FieldCheck {
            agreement: Agreement::Partial,
            ..check
        }
    } else {
        check
    }
}

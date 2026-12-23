//! The licence rule of ADR 0022: what a core, or a crate, and everything built
//! into it, may be licensed under.

use anyhow::{Result, bail};
use spdx::{Expression, LicenseItem, ParseMode};

/// The SPDX identifiers a core's licence expression may rely on. That OFL-1.1 is for
/// fonts alone is for the review to see: an expression does not say what it covers.
const ALLOWED: [&str; 21] = [
    "GPL-3.0-only",
    "GPL-3.0-or-later",
    "AGPL-3.0-only",
    "AGPL-3.0-or-later",
    "GPL-2.0-or-later",
    "LGPL-2.1-or-later",
    "MPL-2.0",
    "MIT",
    "BSD-2-Clause",
    "BSD-3-Clause",
    "ISC",
    "Zlib",
    "CC0-1.0",
    "Unlicense",
    "MIT-0",
    "Apache-2.0",
    "BSL-1.0",
    "BSD-1-Clause",
    "Libpng",
    "OFL-1.1",
    "0BSD",
];

/// The identifiers a crate may rely on besides: the licence of Unicode's data
/// tables, which is permissive.
const ALLOWED_IN_CRATES: [&str; 1] = ["Unicode-3.0"];

/// Code its authors dedicated to the public domain without a licence text,
/// such as the LZMA SDK.
const PUBLIC_DOMAIN: &str = "public-domain";

/// Checks that `expression` is a valid SPDX licence expression that the
/// licence rule allows: every `AND` operand must be allowed, and at least one
/// `OR` operand. An exception (`WITH`) only widens what a licence permits, so
/// it does not change the licence it is attached to.
pub fn check(expression: &str) -> Result<()> {
    check_against(expression, ParseMode::STRICT, &[])
}

/// [`check`] for the `license` key of a crate, which may use the older syntax of
/// crates.io, such as `MIT/Apache-2.0`.
pub fn check_crate(expression: &str) -> Result<()> {
    check_against(expression, ParseMode::LAX, &ALLOWED_IN_CRATES)
}

fn check_against(expression: &str, mode: ParseMode, more: &[&str]) -> Result<()> {
    let parsed = Expression::parse_mode(expression, mode)
        .map_err(|error| anyhow::anyhow!("invalid SPDX expression {expression:?}: {error}"))?;
    let mut refused = Vec::new();
    let allowed = parsed.evaluate(|requirement| {
        let allowed = match &requirement.license {
            LicenseItem::Spdx { id, or_later } => {
                !or_later && (ALLOWED.contains(&id.name) || more.contains(&id.name))
            }
            LicenseItem::Other(reference) => {
                reference.doc_ref.is_none() && reference.lic_ref == PUBLIC_DOMAIN
            }
        };
        if !allowed {
            refused.push(requirement.license.to_string());
        }
        allowed
    });
    if !allowed {
        refused.sort();
        refused.dedup();
        bail!(
            "licence {expression:?} is refused by ADR 0022; not allowed: {}",
            refused.join(", ")
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_allowed_identifier_is_a_valid_spdx_identifier() {
        for id in ALLOWED {
            assert!(check(id).is_ok(), "{id}");
        }
    }

    #[test]
    fn and_needs_every_operand_allowed() {
        assert!(check("GPL-3.0-only AND MPL-2.0 AND BSD-3-Clause").is_ok());
        assert!(check("GPL-3.0-only AND CC-BY-NC-ND-4.0").is_err());
    }

    #[test]
    fn or_needs_one_operand_allowed() {
        assert!(check("MIT OR CC-BY-NC-ND-4.0").is_ok());
        assert!(check("CC-BY-NC-ND-4.0 OR GPL-2.0-only").is_err());
    }

    #[test]
    fn and_binds_tighter_than_or() {
        assert!(check("MIT AND GPL-2.0-only OR ISC").is_ok());
        assert!(check("MIT AND (GPL-2.0-only OR ISC)").is_ok());
        assert!(check("(MIT OR ISC) AND GPL-2.0-only").is_err());
    }

    #[test]
    fn gpl_2_only_and_non_commercial_licences_are_refused() {
        assert!(check("GPL-2.0-only").is_err());
        assert!(check("LicenseRef-NonCommercial").is_err());
        assert!(check("CC-BY-NC-4.0").is_err());
    }

    #[test]
    fn public_domain_code_is_allowed() {
        assert!(check("GPL-3.0-only AND LicenseRef-public-domain").is_ok());
        assert!(check("DocumentRef-other:LicenseRef-public-domain").is_err());
    }

    #[test]
    fn the_or_later_suffix_is_not_an_allowed_identifier() {
        assert!(check("GPL-3.0+").is_err());
    }

    #[test]
    fn an_exception_keeps_the_licence_it_is_attached_to() {
        assert!(check("GPL-3.0-or-later WITH GCC-exception-3.1").is_ok());
        assert!(check("GPL-2.0-only WITH Classpath-exception-2.0").is_err());
    }

    #[test]
    fn a_crate_may_use_the_older_syntax_and_the_licence_of_unicode() {
        for expression in ["MIT/Apache-2.0", "GPL-3.0/MIT", "MIT AND Unicode-3.0"] {
            assert!(check(expression).is_err(), "{expression}");
            assert!(check_crate(expression).is_ok(), "{expression}");
        }
        assert!(check_crate("GPL-2.0-only").is_err());
    }

    #[test]
    fn syntax_errors_are_reported() {
        assert!(check("").is_err());
        assert!(check("MIT AND").is_err());
        assert!(check("Not-A-Licence").is_err());
    }

    #[test]
    fn the_error_names_what_is_refused() {
        let error = check("MIT AND GPL-2.0-only")
            .err()
            .map_or_else(|| "accepted".to_owned(), |error| error.to_string());
        assert!(
            error.contains("GPL-2.0-only") && error.contains("allowed"),
            "{error}"
        );
    }
}

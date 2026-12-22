//! The licence rule of ADR 0022: what a core, and everything built into it,
//! may be licensed under.

use anyhow::{Result, bail};
use spdx::{Expression, LicenseItem};

/// The SPDX identifiers a core's licence expression may rely on.
const ALLOWED: [&str; 20] = [
    "GPL-3.0-only",
    "GPL-3.0-or-later",
    "AGPL-3.0-only",
    "AGPL-3.0-or-later",
    "GPL-2.0-or-later",
    "LGPL-2.1-or-later",
    "MPL-2.0",
    "Apache-2.0",
    "MIT",
    "BSD-2-Clause",
    "BSD-3-Clause",
    "BSD-1-Clause",
    "0BSD",
    "BSL-1.0",
    "ISC",
    "Zlib",
    "CC0-1.0",
    "Unlicense",
    "MIT-0",
    "OFL-1.1",
];

/// Code its authors dedicated to the public domain without a licence text,
/// such as the LZMA SDK.
const PUBLIC_DOMAIN: &str = "public-domain";

/// Checks that `expression` is a valid SPDX licence expression that the
/// licence rule allows: every `AND` operand must be allowed, and at least one
/// `OR` operand. An exception (`WITH`) only widens what a licence permits, so
/// it does not change the licence it is attached to.
pub fn check(expression: &str) -> Result<()> {
    let parsed = Expression::parse(expression)
        .map_err(|error| anyhow::anyhow!("invalid SPDX expression {expression:?}: {error}"))?;
    let mut refused = Vec::new();
    let allowed = parsed.evaluate(|requirement| {
        let allowed = match &requirement.license {
            LicenseItem::Spdx { id, or_later } => !or_later && ALLOWED.contains(&id.name),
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

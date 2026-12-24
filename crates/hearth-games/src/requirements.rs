//! What an engine cannot do without
//! ([ADR 0048](../../../docs/adr/0048-what-a-machine-can-run.md), "Facts").

use std::collections::{BTreeSet, HashMap};

use hearth_machine_report::{Machine, OpenGlEs};
use serde::Deserialize;

/// The table `[requires]` of a manifest.
#[derive(Clone, PartialEq, Eq, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "kebab-case")]
pub(crate) struct Requirements {
    opengl_es: Option<OpenGlEs>,
    /// By architecture, as Rust names it: the extensions that the engine was compiled for.
    #[serde(default)]
    processor: HashMap<String, BTreeSet<String>>,
}

impl Requirements {
    /// Whether `machine`, of `architecture`, has all of these, as far as is known.
    pub(crate) fn are_met(&self, machine: &Machine, architecture: &str) -> bool {
        let gpu = self
            .opengl_es
            .zip(machine.opengl_es)
            .is_none_or(|(needed, offered)| offered >= needed);
        let processor = self
            .processor
            .get(architecture)
            .zip(machine.processor.as_ref())
            .is_none_or(|(needed, offered)| needed.is_subset(offered));
        gpu && processor
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    type TestResult = Result<(), Box<dyn std::error::Error>>;

    fn requirements() -> Result<Requirements, toml::de::Error> {
        toml::from_str(
            r#"
opengl-es = "3.2"
processor.x86_64 = ["sse4_1", "sse4_2"]
"#,
        )
    }

    fn machine(opengl_es: &str, processor: &[&str]) -> Result<Machine, String> {
        Ok(Machine {
            opengl_es: Some(opengl_es.parse()?),
            processor: Some(processor.iter().map(|&name| name.to_owned()).collect()),
            ..Machine::default()
        })
    }

    #[test]
    fn a_machine_has_all_that_an_engine_needs_or_cannot_run_it() -> TestResult {
        let requirements = requirements()?;
        let both = ["avx", "sse4_1", "sse4_2"];
        for (opengl_es, processor, met) in [
            ("3.2", &both[..], true),
            ("4.0", &both, true),
            ("3.10", &both, true),
            ("3.1", &both, false),
            ("3.2", &both[..2], false),
        ] {
            assert_eq!(
                requirements.are_met(&machine(opengl_es, processor)?, "x86_64"),
                met,
                "{opengl_es} {processor:?}"
            );
        }
        Ok(())
    }

    #[test]
    fn what_is_not_known_refuses_nothing() -> TestResult {
        let requirements = requirements()?;
        assert!(requirements.are_met(&Machine::default(), "x86_64"));
        assert!(requirements.are_met(&machine("3.2", &["asimd"])?, "aarch64"));
        assert!(Requirements::default().are_met(&machine("3.0", &[])?, "x86_64"));
        Ok(())
    }

    #[test]
    fn a_requirement_that_does_not_parse_is_an_error() {
        for table in ["opengl-es = 3.2", "opengl-es = \"3\"", "vulkan = \"1.1\""] {
            assert!(toml::from_str::<Requirements>(table).is_err(), "{table}");
        }
    }
}

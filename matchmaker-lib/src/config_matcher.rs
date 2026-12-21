use serde::{Deserialize, Deserializer, Serialize, Serializer};

use nucleo::pattern::CaseMatching;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MatcherBackendKind {
    #[default]
    Nucleo,
    Frizbee,
}

#[derive(Debug, Clone, PartialEq)]
pub enum SpecificMatcherConfig {
    Nucleo(nucleo::Config),
    Frizbee(nucleo::frizbee::Config),
}

#[derive(Debug, Clone, PartialEq)]
pub struct MatcherConfig {
    pub backend: MatcherBackendKind,
    pub specific: SpecificMatcherConfig,
    /// Query casing policy applied when parsing pattern atoms.
    pub case_matching: CaseMatching,
    /// Whether latin characters are normalized to ASCII while matching.
    pub normalize: bool,
    /// Whether hidden columns participate in matching.
    pub match_hidden: bool,
}

impl Default for MatcherConfig {
    fn default() -> Self {
        Self {
            backend: MatcherBackendKind::Nucleo,
            specific: SpecificMatcherConfig::Nucleo(nucleo::Config::DEFAULT),
            case_matching: CaseMatching::Smart,
            normalize: true,
            match_hidden: false,
        }
    }
}

impl From<MatcherConfig> for nucleo::MatcherBackend {
    fn from(c: MatcherConfig) -> Self {
        match c.specific {
            SpecificMatcherConfig::Nucleo(cfg) => nucleo::MatcherBackend::Nucleo(cfg),
            SpecificMatcherConfig::Frizbee(cfg) => nucleo::MatcherBackend::Frizbee(cfg),
        }
    }
}

impl From<nucleo::MatcherBackend> for MatcherConfig {
    fn from(backend: nucleo::MatcherBackend) -> Self {
        match backend {
            nucleo::MatcherBackend::Nucleo(cfg) => Self::from(cfg),
            nucleo::MatcherBackend::Frizbee(cfg) => Self::from(cfg),
        }
    }
}

impl From<nucleo::Config> for MatcherConfig {
    fn from(config: nucleo::Config) -> Self {
        Self {
            backend: MatcherBackendKind::Nucleo,
            specific: SpecificMatcherConfig::Nucleo(config),
            ..Self::default()
        }
    }
}

impl From<nucleo::frizbee::Config> for MatcherConfig {
    fn from(config: nucleo::frizbee::Config) -> Self {
        Self {
            backend: MatcherBackendKind::Frizbee,
            specific: SpecificMatcherConfig::Frizbee(config),
            ..Self::default()
        }
    }
}

// ---------------------------------------------------------------------------
// Helpers & Deserialization
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum CaseMatchingHelper {
    #[default]
    Smart,
    Ignore,
    Respect,
}

impl From<CaseMatching> for CaseMatchingHelper {
    fn from(case: CaseMatching) -> Self {
        match case {
            CaseMatching::Smart => Self::Smart,
            CaseMatching::Ignore => Self::Ignore,
            CaseMatching::Respect => Self::Respect,
            _ => Self::Respect,
        }
    }
}

impl From<CaseMatchingHelper> for CaseMatching {
    fn from(case: CaseMatchingHelper) -> Self {
        match case {
            CaseMatchingHelper::Smart => CaseMatching::Smart,
            CaseMatchingHelper::Ignore => CaseMatching::Ignore,
            CaseMatchingHelper::Respect => CaseMatching::Respect,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
struct NucleoHelper {
    normalize: bool,
    case_matching: CaseMatchingHelper,
    match_hidden: bool,
    prefer_prefix: bool,
    match_paths: bool,
}

impl Default for NucleoHelper {
    fn default() -> Self {
        Self {
            normalize: true,
            case_matching: CaseMatchingHelper::default(),
            match_hidden: false,
            prefer_prefix: nucleo::Config::DEFAULT.prefer_prefix,
            match_paths: false,
        }
    }
}

impl NucleoHelper {
    fn from_parts(
        c: &nucleo::Config,
        case_matching: CaseMatching,
        normalize: bool,
        match_hidden: bool,
    ) -> Self {
        Self {
            normalize,
            case_matching: case_matching.into(),
            match_hidden,
            prefer_prefix: c.prefer_prefix,
            match_paths: false,
        }
    }

    fn into_parts(self) -> (nucleo::Config, CaseMatching, bool, bool) {
        let mut cfg = nucleo::Config::DEFAULT;
        if self.match_paths {
            cfg.set_match_paths();
        }
        cfg.prefer_prefix = self.prefer_prefix;
        (
            cfg,
            self.case_matching.into(),
            self.normalize,
            self.match_hidden,
        )
    }
}

#[derive(Default, Serialize, Deserialize)]
#[serde(remote = "nucleo::frizbee::Scoring", default)]
struct FrizbeeScoringDef {
    match_score: u16,
    mismatch_penalty: u16,
    gap_open_penalty: u16,
    gap_extend_penalty: u16,
    prefix_bonus: u16,
    capitalization_bonus: u16,
    matching_case_bonus: u16,
    exact_match_bonus: u16,
    delimiter_bonus: u16,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
struct FrizbeeHelper {
    normalize: bool,
    case_matching: CaseMatchingHelper,
    match_hidden: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    max_typos: Option<u16>,
    #[serde(flatten, with = "FrizbeeScoringDef")]
    scoring: nucleo::frizbee::Scoring,
}

impl Default for FrizbeeHelper {
    fn default() -> Self {
        let default_cfg = nucleo::frizbee::Config::default();
        Self {
            normalize: true,
            case_matching: CaseMatchingHelper::default(),
            match_hidden: false,
            max_typos: default_cfg.max_typos,
            scoring: default_cfg.scoring,
        }
    }
}

impl FrizbeeHelper {
    fn from_parts(
        c: &nucleo::frizbee::Config,
        case_matching: CaseMatching,
        normalize: bool,
        match_hidden: bool,
    ) -> Self {
        Self {
            normalize,
            case_matching: case_matching.into(),
            match_hidden,
            max_typos: c.max_typos,
            scoring: c.scoring.clone(),
        }
    }

    fn into_parts(self) -> (nucleo::frizbee::Config, CaseMatching, bool, bool) {
        (
            nucleo::frizbee::Config {
                max_typos: self.max_typos,
                scoring: self.scoring,
            },
            self.case_matching.into(),
            self.normalize,
            self.match_hidden,
        )
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "backend", rename_all = "lowercase")]
enum TaggedMatcherHelper {
    Nucleo(NucleoHelper),
    Frizbee(FrizbeeHelper),
}

#[derive(Debug, Clone, Deserialize)]
#[serde(untagged)]
enum MatcherHelperDe {
    Tagged(TaggedMatcherHelper),
    DefaultNucleo(NucleoHelper),
}

impl Serialize for MatcherConfig {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        match &self.specific {
            SpecificMatcherConfig::Nucleo(cfg) => {
                TaggedMatcherHelper::Nucleo(NucleoHelper::from_parts(
                    cfg,
                    self.case_matching,
                    self.normalize,
                    self.match_hidden,
                ))
                .serialize(serializer)
            }
            SpecificMatcherConfig::Frizbee(cfg) => {
                TaggedMatcherHelper::Frizbee(FrizbeeHelper::from_parts(
                    cfg,
                    self.case_matching,
                    self.normalize,
                    self.match_hidden,
                ))
                .serialize(serializer)
            }
        }
    }
}

impl<'de> Deserialize<'de> for MatcherConfig {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let (backend, specific, case_matching, normalize, match_hidden) =
            match MatcherHelperDe::deserialize(deserializer)? {
                MatcherHelperDe::Tagged(TaggedMatcherHelper::Nucleo(h))
                | MatcherHelperDe::DefaultNucleo(h) => {
                    let (cfg, case_matching, normalize, match_hidden) = h.into_parts();
                    (
                        MatcherBackendKind::Nucleo,
                        SpecificMatcherConfig::Nucleo(cfg),
                        case_matching,
                        normalize,
                        match_hidden,
                    )
                }
                MatcherHelperDe::Tagged(TaggedMatcherHelper::Frizbee(h)) => {
                    let (cfg, case_matching, normalize, match_hidden) = h.into_parts();
                    (
                        MatcherBackendKind::Frizbee,
                        SpecificMatcherConfig::Frizbee(cfg),
                        case_matching,
                        normalize,
                        match_hidden,
                    )
                }
            };
        Ok(MatcherConfig {
            backend,
            specific,
            case_matching,
            normalize,
            match_hidden,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_matcher_config_deserialize_nucleo_default() {
        let toml_str = r#"
            normalize = false
            case_matching = "ignore"
            prefer_prefix = true
            match_paths = true
        "#;
        let config: MatcherConfig = toml::from_str(toml_str).unwrap();
        assert_eq!(config.backend, MatcherBackendKind::Nucleo);
        assert_eq!(config.case_matching, CaseMatching::Ignore);
        assert!(!config.normalize);
        match config.specific {
            SpecificMatcherConfig::Nucleo(c) => {
                assert_eq!(c.prefer_prefix, true);
            }
            _ => panic!("expected nucleo config"),
        }
    }

    #[test]
    fn test_matcher_config_deserialize_frizbee() {
        let toml_str = r#"
            backend = "frizbee"
            max_typos = 2
            gap_open_penalty = 12
        "#;
        let config: MatcherConfig = toml::from_str(toml_str).unwrap();
        assert_eq!(config.backend, MatcherBackendKind::Frizbee);
        match &config.specific {
            SpecificMatcherConfig::Frizbee(c) => {
                assert_eq!(c.max_typos, Some(2));
                assert_eq!(c.scoring.gap_open_penalty, 12);

                let haystacks = ["banana", "apple"];
                // "bannana" has a typo compared to haystack "banana"
                let matches = nucleo::frizbee::match_list("bannana", &haystacks, c);
                assert_eq!(matches.len(), 1);
                assert_eq!(haystacks[matches[0].index as usize], "banana");

                let mut strict_config = c.clone();
                strict_config.max_typos = Some(0);
                let strict_matches =
                    nucleo::frizbee::match_list("bannana", &haystacks, &strict_config);
                assert!(
                    strict_matches.is_empty(),
                    "expected 0 matches with max_typos = 0"
                );
            }
            _ => panic!("expected frizbee config"),
        }
        let backend: nucleo::MatcherBackend = config.into();
        match backend {
            nucleo::MatcherBackend::Frizbee(c) => {
                assert_eq!(c.max_typos, Some(2));
                assert_eq!(c.scoring.gap_open_penalty, 12);
            }
            _ => panic!("expected frizbee backend"),
        }
    }

    #[test]
    fn test_matcher_config_serialize_roundtrip() {
        let toml_str = r#"backend = "frizbee"
max_typos = 2
gap_open_penalty = 12
"#;
        let config: MatcherConfig = toml::from_str(toml_str).unwrap();
        let serialized = toml::to_string(&config).unwrap();
        let roundtrip: MatcherConfig = toml::from_str(&serialized).unwrap();
        assert_eq!(config, roundtrip);
    }
}

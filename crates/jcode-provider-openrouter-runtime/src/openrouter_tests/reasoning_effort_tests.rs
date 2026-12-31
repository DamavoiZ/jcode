use super::*;

/// Issue #352: reasoning effort must follow the *model family*, not just the
/// dedicated `deepseek` profile id. A custom compat endpoint (named profile or
/// generic openai-compatible) serving a DeepSeek model supports `/effort`.
#[test]
fn compat_profile_serving_deepseek_model_supports_reasoning_effort() {
    let provider = make_custom_compatible_provider();

    // Non-DeepSeek model on a custom endpoint: no effort support.
    provider.set_model("some-random-model").unwrap();
    assert!(provider.available_efforts().is_empty());
    assert!(provider.set_reasoning_effort("high").is_err());
    assert_eq!(provider.reasoning_effort(), None);

    // DeepSeek-family model: DeepSeek-style efforts become available.
    provider.set_model("deepseek-v4-flash").unwrap();
    assert_eq!(
        provider.available_efforts(),
        vec!["none", "low", "medium", "high", "max", "swarm"]
    );
    provider
        .set_reasoning_effort("high")
        .expect("deepseek model on compat endpoint accepts effort");
    assert_eq!(provider.reasoning_effort(), Some("high".to_string()));
}

/// GPT-family reasoning models served by a direct OpenAI-compatible gateway
/// (e.g. OpenCode Zen's `gpt-5.3-codex-spark`) accept the standard OpenAI
/// `reasoning_effort` field, so the effort command must work for them.
#[test]
fn compat_profile_serving_gpt_family_model_supports_reasoning_effort() {
    let provider = make_custom_compatible_provider();

    for model in [
        "gpt-5.3-codex-spark",
        "gpt-6.1-sol",
        "gpt-5.5",
        "gpt-5.1-codex-mini",
        "o1",
        "o5-mini",
    ] {
        provider.set_model(model).unwrap();
        assert_eq!(
            provider.available_efforts(),
            vec![
                "none", "minimal", "low", "medium", "high", "xhigh", "max", "swarm"
            ],
            "{model} should expose OpenAI effort vocabulary"
        );
        provider
            .set_reasoning_effort("high")
            .unwrap_or_else(|e| panic!("{model} on compat endpoint accepts effort: {e}"));
        assert_eq!(provider.reasoning_effort(), Some("high".to_string()));
        // A direct compatible endpoint receives OpenAI's real max value.
        provider.set_reasoning_effort("max").unwrap();
        assert_eq!(provider.reasoning_effort(), Some("max".to_string()));
    }

    // Explicit config override still wins in the off direction.
    let force_off = OpenRouterProvider {
        reasoning_effort_support: Some(false),
        ..make_custom_compatible_provider()
    };
    force_off.set_model("gpt-5.3-codex-spark").unwrap();
    assert!(force_off.available_efforts().is_empty());
    assert!(force_off.set_reasoning_effort("high").is_err());
}

#[test]
fn compatible_model_switch_clears_an_effort_invalid_for_the_new_vocabulary() {
    let provider = make_custom_compatible_provider();
    provider.set_model("gpt-5.5").unwrap();
    provider.set_reasoning_effort("minimal").unwrap();
    provider.set_model("deepseek-v4").unwrap();
    assert_eq!(provider.reasoning_effort(), None);
    assert!(
        provider.set_reasoning_effort("minimal").is_err(),
        "DeepSeek must reject rather than silently promote minimal to max"
    );
}

/// Issue #352: named-profile config can override effort support explicitly in
/// both directions.
#[test]
fn named_profile_supports_reasoning_effort_config_override() {
    let force_on = OpenRouterProvider {
        reasoning_effort_support: Some(true),
        ..make_custom_compatible_provider()
    };
    force_on.set_model("not-a-deepseek-model").unwrap();
    assert_eq!(
        force_on.available_efforts(),
        vec!["none", "low", "medium", "high", "max", "swarm"]
    );
    force_on
        .set_reasoning_effort("medium")
        .expect("explicit supports_reasoning_effort=true enables effort");
    assert_eq!(force_on.reasoning_effort(), Some("medium".to_string()));

    let force_off = OpenRouterProvider {
        reasoning_effort_support: Some(false),
        ..make_custom_compatible_provider()
    };
    force_off.set_model("deepseek-v4-flash").unwrap();
    assert!(force_off.available_efforts().is_empty());
    assert!(
        force_off.set_reasoning_effort("high").is_err(),
        "explicit supports_reasoning_effort=false suppresses model auto-detection"
    );
}

/// Issue #352: named profiles construct with the user's configured
/// `openai_reasoning_effort` when the profile supports effort, instead of
/// silently ignoring the config.
#[test]
fn named_profile_construction_reads_openai_reasoning_effort_config() {
    let _lock = ENV_LOCK.lock();
    let _namespace = EnvVarGuard::remove("JCODE_OPENROUTER_CACHE_NAMESPACE");

    let config = jcode_base::config::NamedProviderConfig {
        base_url: "https://compat.example.test/v1".to_string(),
        api_key: Some("test".to_string()),
        default_model: Some("deepseek-v4".to_string()),
        supports_reasoning_effort: Some(true),
        ..Default::default()
    };

    let provider =
        OpenRouterProvider::new_named_openai_compatible("custom", &config).expect("provider");
    // Compatible profiles retain their low default when native effort is automatic.
    let initial = provider.reasoning_effort();
    if jcode_base::config::config()
        .provider
        .openai_reasoning_effort
        .is_none()
    {
        assert_eq!(initial.as_deref(), Some("low"));
    } else {
        assert!(initial.is_some(), "configured effort must be honored");
    }
    provider
        .set_reasoning_effort("max")
        .expect("explicitly-enabled profile accepts effort");
}

#[test]
fn named_profile_can_disable_reasoning_model_name_heuristics() {
    let _lock = ENV_LOCK.lock();
    let _namespace = EnvVarGuard::remove("JCODE_OPENROUTER_CACHE_NAMESPACE");
    let config = jcode_base::config::NamedProviderConfig {
        base_url: "https://compat.example.test/v1".to_string(),
        api_key: Some("test".to_string()),
        default_model: Some("gpt-5.5-enterprise".to_string()),
        disable_reasoning_heuristics: true,
        ..Default::default()
    };

    let provider = OpenRouterProvider::new_named_openai_compatible("enterprise", &config).unwrap();
    assert!(provider.available_efforts().is_empty());
    assert!(provider.set_reasoning_effort("high").is_err());
}

#[test]
fn named_profile_model_reasoning_overrides_capability_and_default_effort() {
    let _lock = ENV_LOCK.lock();
    let _namespace = EnvVarGuard::remove("JCODE_OPENROUTER_CACHE_NAMESPACE");
    let config = jcode_base::config::NamedProviderConfig {
        base_url: "https://compat.example.test/v1".to_string(),
        api_key: Some("test".to_string()),
        default_model: Some("reasoning-custom".to_string()),
        disable_reasoning_heuristics: true,
        models: vec![
            jcode_base::config::NamedProviderModelConfig {
                id: "reasoning-custom".to_string(),
                reasoning: Some(true),
                reasoning_effort: Some("high".to_string()),
                ..Default::default()
            },
            jcode_base::config::NamedProviderModelConfig {
                id: "gpt-5-disabled".to_string(),
                reasoning: Some(false),
                ..Default::default()
            },
            jcode_base::config::NamedProviderModelConfig {
                id: "reasoning-mini".to_string(),
                reasoning: Some(true),
                reasoning_effort: Some("low".to_string()),
                ..Default::default()
            },
        ],
        ..Default::default()
    };

    let provider = OpenRouterProvider::new_named_openai_compatible("custom", &config).unwrap();
    assert_eq!(provider.reasoning_effort(), Some("high".to_string()));
    assert!(provider.available_efforts().contains(&"xhigh"));

    provider.set_model("gpt-5-disabled").unwrap();
    assert!(provider.available_efforts().is_empty());
    assert_eq!(provider.reasoning_effort(), None);

    provider.set_model("reasoning-mini").unwrap();
    assert_eq!(provider.reasoning_effort(), Some("low".to_string()));
}

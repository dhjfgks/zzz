//! Advice for the providers whose refusals need a sentence a user can act on:
//! Anthropic's Messages API, Cline's OpenAI-compatible one, and Command Code's
//! Provider API. All three are reached with a pasted key here, and a bare
//! status code (`401`, `429`) says nothing about what to do next.
//!
//! See `docs/providers/llm.md` and `docs/providers/commandcode.md`.

/// The host of Cline's API — what tells Cline's provider apart from any other
/// OpenAI-compatible one (`docs/providers/llm.md`).
const CLINE_API_HOST: &str = "api.cline.bot";

/// Command Code's Provider API host (`docs/providers/commandcode.md`).
const COMMANDCODE_API_HOST: &str = "api.commandcode.ai";

/// Is `base` Cline's own API? What sends a key's refusals to [`cline_advice`].
#[must_use]
pub fn is_cline_base(base: &str) -> bool {
    url::Url::parse(base.trim())
        .ok()
        .and_then(|url| {
            url.host_str()
                .map(|host| host.eq_ignore_ascii_case(CLINE_API_HOST))
        })
        .unwrap_or(false)
}

/// Is `base` Command Code's Provider API? What sends a refusal to
/// [`commandcode_advice`].
#[must_use]
pub fn is_commandcode_base(base: &str) -> bool {
    url::Url::parse(base.trim())
        .ok()
        .and_then(|url| {
            url.host_str()
                .map(|host| host.eq_ignore_ascii_case(COMMANDCODE_API_HOST))
        })
        .unwrap_or(false)
}

/// Explain a Command Code refusal. The Provider API distinguishes a plan
/// without API access, a model outside the plan, exhausted credits, a rolling
/// window, and a ZDR request with no capable upstream; each has a different
/// next step (`docs/providers/commandcode.md`).
#[must_use]
pub fn commandcode_advice(status: u16, body: &str) -> Option<String> {
    let lower = body.to_ascii_lowercase();
    if lower.contains("cmd_zdr_no_providers") {
        return Some(zeroth_state::i18n::app::commandcode_zdr_no_providers().to_string());
    }
    if lower.contains("upgrade_required")
        || (lower.contains("go plan") && lower.contains("api access"))
    {
        return Some(zeroth_state::i18n::app::commandcode_go_plan().to_string());
    }
    if lower.contains("model_not_in_plan") {
        return Some(zeroth_state::i18n::app::commandcode_model_not_in_plan().to_string());
    }
    if status == 413 {
        return Some(zeroth_state::i18n::app::commandcode_request_too_large().to_string());
    }
    if status == 402
        || lower.contains("premium_credits_exhausted")
        || lower.contains("insufficient credits")
    {
        return Some(zeroth_state::i18n::app::commandcode_out_of_credits().to_string());
    }
    match status {
        401 => Some(zeroth_state::i18n::app::commandcode_rejected_key().to_string()),
        429 => Some(zeroth_state::i18n::app::commandcode_rate_limited().to_string()),
        // 503/529 是上游过载：请求本身没问题，重试花完之后还失败就明说。
        503 | 529 => Some(zeroth_state::i18n::app::commandcode_overloaded().to_string()),
        _ => None,
    }
}

/// Explain an Anthropic refusal in terms the user can act on. The wire bodies
/// name an error code and little else.
#[must_use]
pub fn anthropic_advice(status: u16, body: &str) -> Option<String> {
    let lower = body.to_ascii_lowercase();
    if lower.contains("enforced_spend_limit_reached") {
        return Some(zeroth_state::i18n::app::anthropic_spend_limit().to_string());
    }
    let code = serde_json::from_str::<serde_json::Value>(body)
        .ok()
        .and_then(|v| {
            v.get("error").and_then(|e| {
                e.as_str().map(str::to_string).or_else(|| {
                    e.get("type")
                        .or_else(|| e.get("code"))
                        .and_then(|t| t.as_str())
                        .map(str::to_string)
                })
            })
        })
        .unwrap_or_default();
    match (status, code.as_str()) {
        (401, _) | (_, "invalid_token" | "authentication_error") => {
            Some(zeroth_state::i18n::app::anthropic_rejected_key().to_string())
        }
        // A valid credential without the reach: a permission problem, not an
        // expiry, so "enter it again" would be the wrong advice.
        (403, _) | (_, "permission_error") => {
            Some(zeroth_state::i18n::app::anthropic_no_permission().to_string())
        }
        (429, _) => Some(zeroth_state::i18n::app::anthropic_rate_limited().to_string()),
        _ => None,
    }
}

/// Explain a refused Cline request. The statuses are Cline's own documented
/// meanings: a 401 is the key, a 402 is the account's balance, and a 403 is
/// the credential's reach. The plan refusals are *messages* rather than
/// statuses and outrank the status carrying them.
#[must_use]
pub fn cline_advice(status: u16, body: &str) -> Option<String> {
    plan_advice(body).or_else(|| match status {
        401 => Some(zeroth_state::i18n::app::cline_rejected_key().to_string()),
        402 => Some(zeroth_state::i18n::app::cline_out_of_credits().to_string()),
        403 => Some(zeroth_state::i18n::app::cline_no_permission().to_string()),
        _ => None,
    })
}

/// The words Cline's API refuses a `cline-pass/…` model with when the account
/// has no ClinePass subscription.
const NOT_SUBSCRIBED_REFUSAL: &str = "the user is not subscribed to required model plan";

/// The sentence Cline's own client shows in that refusal's place.
const NOT_SUBSCRIBED_SHOWN: &str = "no access to clinepass subscription models";

/// The words Cline's API refuses an organization account's ClinePass request
/// with.
const ORG_SUBSCRIPTION_REFUSAL: &str =
    "organization accounts cannot use individual model inference subscriptions";

/// What every ClinePass limit refusal says, whichever window ran out.
const CLINEPASS_LIMIT: &str = "clinepass limit";

/// The sentence for a refusal about Cline's **plan** rather than the key.
fn plan_advice(body: &str) -> Option<String> {
    let lower = body.to_ascii_lowercase();
    if lower.contains(ORG_SUBSCRIPTION_REFUSAL) {
        return Some(zeroth_state::i18n::app::clinepass_org_account().to_string());
    }
    if lower.contains(CLINEPASS_LIMIT) {
        let what = clinepass_window(body).map_or_else(
            || zeroth_state::i18n::app::clinepass_default_window().to_string(),
            zeroth_state::i18n::app::clinepass_window_limit,
        );
        return Some(zeroth_state::i18n::app::clinepass_limit(&what));
    }
    if lower.contains(NOT_SUBSCRIBED_REFUSAL) || lower.contains(NOT_SUBSCRIBED_SHOWN) {
        return Some(zeroth_state::i18n::app::clinepass_not_subscribed().to_string());
    }
    None
}

/// Which ClinePass window a limit refusal names — `5-hour`, `weekly`,
/// `monthly` — read out of the server's own sentence. `None` when the
/// sentence is not in that shape.
fn clinepass_window(body: &str) -> Option<&str> {
    const LEAD: &str = "you have reached your ";
    let lower = body.to_ascii_lowercase();
    let start = lower.find(LEAD)? + LEAD.len();
    let end = start + lower[start..].find(&format!(" {CLINEPASS_LIMIT}"))?;
    let window = body[start..end].trim();
    (!window.is_empty() && window.len() <= 24 && !window.contains(['.', '"', '\n']))
        .then_some(window)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_anthropic_401_names_the_key_and_where_to_get_one() {
        let advice = anthropic_advice(401, r#"{"error":{"type":"authentication_error"}}"#).unwrap();
        assert!(advice.contains("API key"), "{advice}");
        assert!(advice.contains("platform.claude.com"), "{advice}");
    }

    #[test]
    fn an_anthropic_spend_limit_is_not_an_auth_problem() {
        let advice =
            anthropic_advice(400, r#"{"error":{"type":"enforced_spend_limit_reached"}}"#).unwrap();
        assert!(advice.contains("spend limit"), "{advice}");
    }

    #[test]
    fn a_commandcode_503_says_the_upstream_is_overloaded_not_the_request() {
        let advice = commandcode_advice(
            503,
            r#"{"error":{"message":"Upstream model provider is temporarily unavailable.","type":"overloaded_error"}}"#,
        )
        .unwrap();
        assert!(advice.contains("overloaded"), "{advice}");
        assert!(advice.contains("retried"), "{advice}");
    }

    #[test]
    fn a_cline_401_names_the_key_rather_than_a_sign_in() {
        let advice = cline_advice(401, "").unwrap();
        assert!(advice.contains("API key"), "{advice}");
        assert!(!advice.contains("sign in again"), "{advice}");
    }

    #[test]
    fn a_cline_plan_refusal_outranks_the_status_that_carried_it() {
        let advice = cline_advice(403, NOT_SUBSCRIBED_SHOWN).unwrap();
        assert!(advice.contains("ClinePass"), "{advice}");
    }

    #[test]
    fn a_named_plan_window_rides_the_limit_advice() {
        let advice = cline_advice(
            429,
            "You have reached your 5-hour Clinepass limit. Please try again later.",
        )
        .unwrap();
        assert!(advice.contains("5-hour"), "{advice}");
    }

    #[test]
    fn an_unrecognised_status_gets_no_advice() {
        assert_eq!(anthropic_advice(418, "teapot"), None);
        assert_eq!(cline_advice(418, "teapot"), None);
        assert_eq!(commandcode_advice(418, "teapot"), None);
    }

    #[test]
    fn cline_s_own_host_is_told_from_every_other_base() {
        assert!(is_cline_base("https://api.cline.bot/api/v1"));
        assert!(!is_cline_base("https://openrouter.ai/api/v1"));
        assert!(!is_cline_base(""));
    }

    #[test]
    fn commandcode_s_own_host_is_told_from_every_other_base() {
        assert!(is_commandcode_base(
            "https://api.commandcode.ai/provider/v1"
        ));
        assert!(!is_commandcode_base("https://api.cline.bot/api/v1"));
        assert!(!is_commandcode_base(""));
    }

    #[test]
    fn a_commandcode_401_names_the_key_page() {
        let advice = commandcode_advice(
            401,
            r#"{"error":{"type":"authentication_error","message":"invalid key"}}"#,
        )
        .unwrap();
        assert!(advice.contains("API key"), "{advice}");
        assert!(advice.contains("commandcode.ai/settings/keys"), "{advice}");
    }

    #[test]
    fn a_commandcode_go_refusal_names_the_plan_and_the_fix() {
        let advice = commandcode_advice(
            403,
            r#"{"error":{"code":"upgrade_required","message":"Your Go plan doesn't include API access."}}"#,
        )
        .unwrap();
        assert!(advice.contains("Go plan"), "{advice}");
        assert!(advice.contains("extra credits"), "{advice}");
    }

    #[test]
    fn a_commandcode_model_refusal_says_the_plan_lacks_it() {
        let advice =
            commandcode_advice(403, "MODEL_NOT_IN_PLAN: claude-opus-5-5 is not included").unwrap();
        assert!(advice.contains("Command Code plan"), "{advice}");
    }

    #[test]
    fn a_commandcode_402_is_about_credits_not_the_key() {
        let advice = commandcode_advice(402, "").unwrap();
        assert!(advice.contains("credits"), "{advice}");
        assert!(!advice.contains("API key"), "{advice}");
    }

    #[test]
    fn a_commandcode_429_names_the_rolling_windows() {
        let advice = commandcode_advice(429, "").unwrap();
        assert!(advice.contains("5-hour"), "{advice}");
        assert!(advice.contains("weekly"), "{advice}");
    }

    #[test]
    fn a_commandcode_zdr_refusal_names_the_header() {
        let advice =
            commandcode_advice(422, r#"{"error":{"code":"cmd_zdr_no_providers"}}"#).unwrap();
        assert!(advice.contains("zero-data-retention"), "{advice}");
        assert!(advice.contains("x-cmd-zdr"), "{advice}");
    }

    #[test]
    fn a_commandcode_413_names_the_size_limit() {
        let advice = commandcode_advice(413, "").unwrap();
        assert!(advice.contains("32 MiB"), "{advice}");
    }
}

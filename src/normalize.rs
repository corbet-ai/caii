//! Vendor, model-ID, and family normalization helpers.

/// Canonicalizes a vendor/provider string so `models.dev` and `litellm`
/// refer to the same serving vendor by the same name.
pub(crate) fn normalize_vendor(raw: &str) -> String {
    let lower = raw.trim().to_ascii_lowercase();
    match lower.as_str() {
        "gemini" => "google".to_string(),
        "vertex_ai-anthropic_models" => "google-vertex-anthropic".to_string(),
        s if s == "vertex_ai" || s.starts_with("vertex_ai-") => "google-vertex".to_string(),
        "bedrock" | "bedrock_converse" => "amazon-bedrock".to_string(),
        "fireworks_ai" => "fireworks-ai".to_string(),
        "together_ai" => "togetherai".to_string(),
        "github_copilot" => "github-copilot".to_string(),
        "vercel_ai_gateway" => "vercel".to_string(),
        "azure_ai" => "azure".to_string(),
        "nvidia_nim" => "nvidia".to_string(),
        "cloudflare" => "cloudflare-workers-ai".to_string(),
        "novita" => "novita-ai".to_string(),
        "text-completion-openai" => "openai".to_string(),
        "text-completion-codestral" => "mistral".to_string(),
        _ => lower,
    }
}

/// Strips a leading `<raw_provider>/` or `<canonical_vendor>/` prefix from a
/// LiteLLM model key to recover the ID the serving vendor uses.
pub(crate) fn strip_litellm_vendor_prefix(
    key: &str,
    raw_provider: &str,
    canonical_vendor: &str,
) -> String {
    let trimmed = key.trim();
    let lower = trimmed.to_ascii_lowercase();

    for prefix in [raw_provider.trim(), canonical_vendor.trim()] {
        if prefix.is_empty() {
            continue;
        }
        let prefix_lower = prefix.to_ascii_lowercase();
        if lower.starts_with(&prefix_lower)
            && trimmed.as_bytes().get(prefix_lower.len()) == Some(&b'/')
        {
            let rest = &trimmed[prefix_lower.len() + 1..];
            if !rest.is_empty() {
                return rest.to_string();
            }
        }
    }

    trimmed.to_string()
}

/// The last part of a model's name without what a cloud writes around it: its address in front
/// (`us.anthropic.`), its own version (`-v1:0`) and other marks behind (`:free`, `@default`).
/// Where a p stands for the point of a number, as in `glm-5p3`, it becomes the point.
pub(crate) fn bare(name: &str) -> String {
    let last = name.rsplit('/').find(|part| !part.is_empty());
    let last = last.unwrap_or(name);
    let marked = last.split_once(':').filter(|(name, _)| !name.is_empty());
    let (mut bare, mark) = marked.unwrap_or((last, ""));
    // Amazon writes both together. A `v2` without the colon belongs to the name.
    if let Some(name) = without_version(bare)
        && is_number(mark)
    {
        bare = name;
    }
    bare = bare.strip_suffix("@default").unwrap_or(bare);
    // Region and maker, each a word with a dot behind it; one region has a hyphen. A dot before a
    // digit is the point of a number, as in `FLUX.1` and `gpt-5.4`.
    bare = bare.strip_prefix("us-gov.").unwrap_or(bare);
    while let Some((word, rest)) = bare.split_once('.')
        && !word.is_empty()
        && word.bytes().all(|b| b.is_ascii_alphanumeric())
        && rest.starts_with(|c: char| c.is_ascii_alphabetic())
    {
        bare = rest;
    }
    let mut plain = String::with_capacity(bare.len());
    let mut letters = bare.chars().peekable();
    while let Some(c) = letters.next() {
        let in_number = plain.ends_with(|c: char| c.is_ascii_digit())
            && letters.peek().is_some_and(char::is_ascii_digit);
        plain.push(if c == 'p' && in_number { '.' } else { c });
    }
    plain
}

fn is_number(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit())
}

/// Without a `-v1` at the end.
fn without_version(s: &str) -> Option<&str> {
    let (name, version) = s.rsplit_once("-v")?;
    is_number(version).then_some(name)
}

/// Produces a normalized model family name without vendor prefix and date suffix.
pub fn normalize_family(model: &str) -> String {
    let s = model.trim().to_ascii_lowercase();
    // OpenRouter puts a tilde in front of some.
    let mut s = bare(s.strip_prefix('~').unwrap_or(&s));
    // Bedrock's version may also follow a date without the colon:
    // "claude-haiku-4-5-20251001-v1" -> "claude-haiku-4-5-20251001".
    if let Some(dated) = without_version(&s)
        && strip_date_suffix(dated).is_some()
    {
        s = dated.to_string();
    }

    // Strip trailing date suffixes (repeat in case of stacked suffixes).
    while let Some(stripped) = strip_date_suffix(&s) {
        if stripped.is_empty() {
            break;
        }
        s = stripped.to_string();
    }

    s
}

/// The last `n` bytes of a longer `s` and where they start, when they are all ASCII: no date
/// holds anything else, and a name may.
fn ascii_tail(s: &str, n: usize) -> Option<(usize, &str)> {
    let split = s.len().checked_sub(n).filter(|split| *split > 0)?;
    let tail = s.get(split..)?;
    tail.is_ascii().then_some((split, tail))
}

fn strip_date_suffix(s: &str) -> Option<&str> {
    // 1. -YYYY-MM-DD (11 bytes)
    if let Some((split, tail)) = ascii_tail(s, 11) {
        let b = tail.as_bytes();
        if (b[0] == b'-' || b[0] == b'@')
            && b[5] == b'-'
            && b[8] == b'-'
            && is_year(&tail[1..5])
            && is_month(&tail[6..8])
            && is_day(&tail[9..11])
        {
            return Some(&s[..split]);
        }
    }

    // 2. -YYYYMMDD or @YYYYMMDD (9 bytes)
    if let Some((split, tail)) = ascii_tail(s, 9) {
        let b = tail.as_bytes();
        if (b[0] == b'-' || b[0] == b'@')
            && is_year(&tail[1..5])
            && is_month(&tail[5..7])
            && is_day(&tail[7..9])
        {
            return Some(&s[..split]);
        }
    }

    // 3. -YYYY-MM or -MM-YYYY (8 bytes)
    if let Some((split, tail)) = ascii_tail(s, 8) {
        let b = tail.as_bytes();
        if b[0] == b'-' && b[5] == b'-' && is_year(&tail[1..5]) && is_month(&tail[6..8]) {
            return Some(&s[..split]);
        }
        if b[0] == b'-' && b[3] == b'-' && is_month(&tail[1..3]) && is_year(&tail[4..8]) {
            return Some(&s[..split]);
        }
    }

    // 4. -YYMM or -MMDD (5 bytes, e.g. -2508, -2603, -0309, -0125)
    if let Some((split, tail)) = ascii_tail(s, 5) {
        let b = tail.as_bytes();
        if b[0] == b'-' && tail[1..5].bytes().all(|c| c.is_ascii_digit()) {
            let first = &tail[1..3];
            let second = &tail[3..5];
            let is_yymm = is_short_year(first) && is_month(second);
            let is_mmdd = is_month(first) && is_day(second);
            if is_yymm || is_mmdd {
                return Some(&s[..split]);
            }
        }
    }

    None
}

fn parse_u16(s: &str) -> Option<u16> {
    if s.bytes().all(|b| b.is_ascii_digit()) {
        s.parse::<u16>().ok()
    } else {
        None
    }
}

fn is_year(s: &str) -> bool {
    matches!(parse_u16(s), Some(2000..=2099))
}

fn is_short_year(s: &str) -> bool {
    matches!(parse_u16(s), Some(20..=35))
}

fn is_month(s: &str) -> bool {
    matches!(parse_u16(s), Some(1..=12))
}

fn is_day(s: &str) -> bool {
    matches!(parse_u16(s), Some(1..=31))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_vendors() {
        assert_eq!(normalize_vendor("gemini"), "google");
        assert_eq!(normalize_vendor("bedrock"), "amazon-bedrock");
        assert_eq!(normalize_vendor("bedrock_converse"), "amazon-bedrock");
        assert_eq!(normalize_vendor("vertex_ai"), "google-vertex");
        assert_eq!(
            normalize_vendor("vertex_ai-anthropic_models"),
            "google-vertex-anthropic"
        );
        assert_eq!(normalize_vendor("openai"), "openai");
    }

    #[test]
    fn strips_litellm_prefixes() {
        assert_eq!(
            strip_litellm_vendor_prefix("gemini/gemini-2.5-pro", "gemini", "google"),
            "gemini-2.5-pro"
        );
        assert_eq!(
            strip_litellm_vendor_prefix("mistral/codestral-2508", "mistral", "mistral"),
            "codestral-2508"
        );
        assert_eq!(
            strip_litellm_vendor_prefix("openrouter/openai/gpt-5.4", "openrouter", "openrouter"),
            "openai/gpt-5.4"
        );
        assert_eq!(
            strip_litellm_vendor_prefix("gpt-5.4", "openai", "openai"),
            "gpt-5.4"
        );
    }

    #[test]
    fn a_name_that_is_not_ascii_is_kept_and_still_loses_its_date() {
        for name in [
            "aé1234",
            "é-123456",
            "é-1234567",
            "a-202é010",
            "aaaaé-12345678",
            "モデル-モデル",
            "é2025-01-01",
        ] {
            assert_eq!(normalize_family(name), name);
        }
        assert_eq!(normalize_family("qwené-20250101"), "qwené");
        assert_eq!(normalize_family("é-2508"), "é");
    }

    #[test]
    fn what_a_cloud_writes_around_a_name_is_no_part_of_it() {
        for name in [
            "bedrock/eu-west-1/eu.anthropic.claude-opus-5.5-v1:0",
            "us-gov.anthropic.claude-opus-5.5",
            "vertex_ai/claude-opus-5.5@default",
            "openrouter/anthropic/claude-opus-5.5:free",
            "accounts/fireworks/models/claude-opus-5p5",
        ] {
            assert_eq!(bare(name), "claude-opus-5.5", "{name}");
        }
        // What only looks like an address or a mark stays: these are other models.
        for name in [
            "gpt-5.4",
            "FLUX.1-dev",
            "glm5.3",
            "voyage-v2",
            "film-720p",
            "7p-b",
            "é.1",
            ".",
            "a.",
            ":free",
            "",
        ] {
            assert_eq!(bare(name), name);
        }
        assert_eq!(bare("voyage-v2:free"), "voyage-v2");
        assert_eq!(bare("maker/name/"), "name");
        assert_eq!(bare("moonshotai.kimi-k2.5"), "kimi-k2.5");
        assert_eq!(bare("ai21.jamba-mini-v1:0"), "jamba-mini");
    }

    #[test]
    fn normalizes_families() {
        assert_eq!(
            normalize_family("claude-opus-4-5-20251101"),
            "claude-opus-4-5"
        );
        assert_eq!(
            normalize_family("us.anthropic.claude-haiku-4-5-20251001-v1:0"),
            "claude-haiku-4-5"
        );
        assert_eq!(
            normalize_family("azure/gpt-realtime-2.1-2026-07-07"),
            "gpt-realtime-2.1"
        );
        assert_eq!(normalize_family("mistral/codestral-2508"), "codestral");
        assert_eq!(normalize_family("openai/gpt-5.4"), "gpt-5.4");
        assert_eq!(
            normalize_family("gemini/gemini-2.5-flash-preview-09-2025"),
            "gemini-2.5-flash-preview"
        );
        assert_eq!(
            normalize_family("~anthropic/claude-sonnet-latest:tee"),
            "claude-sonnet-latest"
        );
        assert_eq!(
            normalize_family("Qwen/Qwen3-Embedding-8B"),
            "qwen3-embedding-8b"
        );
    }
}

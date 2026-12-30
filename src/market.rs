//! The market seen by model: what each can do, what it costs, and everyone who sells it.
//!
//! The catalogues list offers, one line per seller and model, and every seller spells a model its
//! own way. Here the lines of one model come together.

use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::ModelRow;
use crate::decimal::scale_decimal_str;

/// One model, whoever sells it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Model {
    /// `maker/model`, as models.dev names it at every seller; where it does not, the name the
    /// sellers use.
    pub name: String,
    pub reads: Vec<String>,
    pub writes: Vec<String>,
    pub tools: Option<bool>,
    pub context_tokens: Option<u64>,
    /// What the maker asks for it. Where the maker sells none or gives no price, that of the
    /// seller in the middle, see `price_by_maker`.
    pub price: Option<Price>,
    pub price_by_maker: bool,
    /// The cheapest first; at the end those that name no price.
    pub sellers: Vec<Seller>,
}

/// One seller's offer of a model.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Seller {
    pub seller: String,
    /// What the seller calls it.
    pub model: String,
    /// None: free, part of a plan, or not said. The catalogues write 0 for all three.
    pub price: Option<Price>,
    /// Where the seller describes its models.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub page: Option<String>,
}

/// A price above zero in US dollars, as exact decimals.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Price {
    /// Per million tokens.
    Tokens {
        read: String,
        written: String,
        /// For what the seller still holds from the question before, mostly a tenth of `read`.
        /// None where it asks no other price for that, or does not say.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        read_again: Option<String>,
    },
    /// For each picture, second, page …
    Each { amount: String, unit: String },
}

/// LiteLLM's names of the prices that say what one piece costs, with the unit and the power of ten
/// between the two. The first one an offer has is its price. Left out are prices for extras (a
/// web search during an answer) and for single sizes, but for that of the usual picture: 1K, about
/// a megapixel.
const PIECES: [(&str, &str, i32); 12] = [
    ("output_cost_per_image", "picture", 0),
    ("output_cost_per_image_1K", "picture", 0),
    ("output_cost_per_pixel", "megapixel", 6),
    ("output_cost_per_second", "second", 0),
    ("output_cost_per_video_per_second", "second", 0),
    ("output_cost_per_video", "film", 0),
    ("input_cost_per_second", "second", 0),
    ("input_cost_per_character", "million characters", 6),
    ("output_cost_per_character", "million characters", 6),
    ("ocr_cost_per_page", "page", 0),
    ("input_cost_per_query", "query", 0),
    ("output_cost_per_billable_unit", "unit", 0),
];

impl Price {
    fn of(row: &ModelRow) -> Option<Self> {
        let writes_text = row.modalities_out.iter().any(|out| out == "text");
        let tokens = || {
            let part = |p: &Option<String>| p.clone().unwrap_or_else(|| "0".to_owned());
            // Pictures and sound are made of tokens too, and those have a price of their own.
            let made = || {
                row.modalities_out.iter().find_map(|what| {
                    let field = format!("output_cost_per_{what}_token");
                    scale_decimal_str(row.unit_prices.get(&field)?, 6)
                })
            };
            let special = if writes_text { None } else { made() };
            let read = part(&row.price_input);
            let written = special.unwrap_or_else(|| part(&row.price_output));
            let again = row.price_cache_read.clone();
            (number(&read) > 0.0 || number(&written) > 0.0).then_some(Self::Tokens {
                read,
                written,
                // The catalogues write 0 where they do not know.
                read_again: again.filter(|price| number(price) > 0.0),
            })
        };
        let piece = || {
            PIECES.iter().find_map(|(field, unit, power)| {
                let amount = scale_decimal_str(row.unit_prices.get(*field)?, *power)?;
                (number(&amount) > 0.0).then(|| Self::Each {
                    amount,
                    unit: (*unit).to_owned(),
                })
            })
        };
        // Whoever orders a picture, a film or speech wants to know what one costs. A model that
        // writes is paid by the token, and a price by the piece beside that is for an extra.
        if writes_text {
            tokens().or_else(piece)
        } else {
            piece().or_else(tokens)
        }
    }

    /// What it is counted in: only prices in the same unit can be compared.
    pub fn unit(&self) -> &str {
        match self {
            Self::Tokens { .. } => "million tokens",
            Self::Each { unit, .. } => unit,
        }
    }

    /// What so many tokens cost, in US dollars. None for a price by the piece.
    pub fn of_tokens(&self, read: u64, read_again: u64, written: u64) -> Option<f64> {
        let Self::Tokens {
            read: first,
            written: out,
            read_again: again,
        } = self
        else {
            return None;
        };
        let cost = |tokens: u64, price: &str| tokens as f64 * number(price) / 1e6;
        let again = again.as_ref().unwrap_or(first);
        Some(cost(read, first) + cost(read_again, again) + cost(written, out))
    }

    /// Cheap before dear. An answer costs mostly by what is written.
    pub fn compare(&self, other: &Self) -> Ordering {
        let amounts = |p: &Self| match p {
            Self::Tokens { read, written, .. } => (number(written), number(read)),
            Self::Each { amount, .. } => (number(amount), 0.0),
        };
        let ((a, a2), (b, b2)) = (amounts(self), amounts(other));
        (self.unit().cmp(other.unit()))
            .then(a.total_cmp(&b))
            .then(a2.total_cmp(&b2))
    }
}

/// For comparing only: what is shown stays the exact decimal.
fn number(decimal: &str) -> f64 {
    decimal.parse().unwrap_or(0.0)
}

/// Letters and digits alone, in lower case: `Opus 5.5` and `opus-5-5` are the same.
pub fn squeezed(name: &str) -> String {
    name.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

/// The last part of a model's name, [`squeezed`] and without what follows a colon, so that
/// `openrouter/anthropic/claude-opus-5.5:free` and `claude-opus-5-5` are the same.
pub fn tail(name: &str) -> String {
    let last = name.rsplit('/').next().unwrap_or(name);
    squeezed(last.split(':').next().unwrap_or(last))
}

/// [`tail`] without what a cloud writes around a name, so that `claude-opus-5-5` is also
/// `us.anthropic.claude-opus-5-5-v1:0`, `claude-opus-5-5@default` and `claude-opus-5p5`.
fn tail_in_a_cloud(name: &str) -> String {
    let last = name.rsplit('/').next().unwrap_or(name);
    let (mut bare, mark) = last.split_once(':').unwrap_or((last, ""));
    let is_number = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    // Amazon's own version of an offer. A `v2` without the colon belongs to the name.
    if let Some((name, version)) = bare.rsplit_once("-v")
        && is_number(version)
        && is_number(mark)
    {
        bare = name;
    }
    bare = bare.strip_suffix("@default").unwrap_or(bare);
    // Region and maker, each a word of letters with a dot behind it.
    while let Some((word, rest)) = bare.split_once('.')
        && !word.is_empty()
        && word.bytes().all(|b| b.is_ascii_alphabetic())
    {
        bare = rest;
    }
    // Fireworks writes a p for the point of a number.
    let mut plain = String::with_capacity(bare.len());
    let mut letters = bare.chars().peekable();
    while let Some(c) = letters.next() {
        let in_number = plain.ends_with(|c: char| c.is_ascii_digit())
            && letters.peek().is_some_and(char::is_ascii_digit);
        plain.push(if c == 'p' && in_number { '.' } else { c });
    }
    squeezed(&plain)
}

/// The offers in `rows` that still stand, by model, in the order of the models' names.
///
/// models.dev names the model of nine offers in ten. Of the others, one whose name ends like
/// exactly one of those models is that model, with or without the marks of a cloud; the rest go by
/// their full names. Nothing is guessed from a similar name: `…/flux/text-to-image` and
/// `…/imagen/text-to-image` end alike.
pub fn models(rows: &[ModelRow]) -> Vec<Model> {
    let mut known: BTreeMap<String, BTreeSet<&str>> = BTreeMap::new();
    for name in rows.iter().filter_map(|row| row.canonical.as_deref()) {
        known.entry(tail(name)).or_default().insert(name);
    }
    let name_of = |row: &ModelRow| {
        let the_one = |end: String| {
            let names = known.get(&end)?;
            (names.len() == 1).then(|| names.first().copied())?
        };
        // As it is written first: in `deepseek.v3.1` the maker is a part of the name.
        let same_end =
            || the_one(tail(&row.model)).or_else(|| the_one(tail_in_a_cloud(&row.model)));
        match row.canonical.as_deref().or_else(same_end) {
            Some(name) => name.to_owned(),
            None => row.model.to_lowercase(),
        }
    };
    let mut by_model: BTreeMap<String, Vec<&ModelRow>> = BTreeMap::new();
    for row in rows.iter().filter(|row| !row.withdrawn) {
        by_model.entry(name_of(row)).or_default().push(row);
    }
    by_model
        .into_iter()
        .map(|(name, offers)| model(name, &offers))
        .collect()
}

fn model(name: String, offers: &[&ModelRow]) -> Model {
    // What the maker says of its own model counts, then what most sellers say: some resellers
    // claim that a model for text makes pictures.
    let maker = name.split_once('/').map(|(maker, _)| maker);
    let own = offers
        .iter()
        .copied()
        .filter(|row| Some(row.vendor.as_str()) == maker)
        // It may sell variants under the same name, and those have longer names of their own.
        .min_by_key(|row| (row.model.len(), row.model.as_str()));
    let list = |of: fn(&ModelRow) -> &Vec<String>| {
        let own = own.map(of).filter(|list| !list.is_empty()).cloned();
        let all = offers.iter().map(|row| of(row).clone());
        own.or_else(|| most(all.filter(|list| !list.is_empty())))
            .unwrap_or_default()
    };
    let mut sellers: Vec<Seller> = offers
        .iter()
        .map(|row| Seller {
            seller: row.vendor.clone(),
            model: row.model.clone(),
            price: Price::of(row),
            page: row.page.clone(),
        })
        .collect();
    sellers.sort_by(|a, b| {
        let by_price = match (&a.price, &b.price) {
            (Some(a), Some(b)) => a.compare(b),
            (a, b) => b.is_some().cmp(&a.is_some()),
        };
        by_price.then_with(|| (&a.seller, &a.model).cmp(&(&b.seller, &b.model)))
    });
    let own_price = own.and_then(Price::of);
    // models.dev has no word for vectors and says that an embedding model writes text.
    let vectors = vec!["embedding".to_owned()];
    let makes_vectors = offers.iter().any(|row| row.modalities_out == vectors);
    Model {
        reads: list(|row| &row.modalities_in),
        writes: if makes_vectors {
            vectors
        } else {
            list(|row| &row.modalities_out)
        },
        tools: own
            .and_then(|row| row.tool_calls)
            .or_else(|| most(offers.iter().filter_map(|row| row.tool_calls))),
        // Some write 0 where a model has none, or where they do not know.
        context_tokens: own
            .and_then(|row| row.context_window)
            .filter(|tokens| *tokens > 0)
            .or_else(|| {
                let said = offers.iter().filter_map(|row| row.context_window);
                most(said.filter(|tokens| *tokens > 0))
            }),
        price_by_maker: own_price.is_some(),
        price: own_price.or_else(|| middle(&sellers)),
        sellers,
        name,
    }
}

/// What is said most often; of two that are said as often, the larger.
fn most<T: Ord>(said: impl Iterator<Item = T>) -> Option<T> {
    let mut times: BTreeMap<T, usize> = BTreeMap::new();
    for value in said {
        *times.entry(value).or_default() += 1;
    }
    let most = times.into_iter().max_by_key(|(_, times)| *times);
    most.map(|(value, _)| value)
}

/// The price of the seller in the middle, among those who count in the most usual unit. The
/// average would follow the few who ask ten times as much. A cloud that sells a model in thirty
/// regions is one seller, and its price is that of its own offer in the middle.
fn middle(sellers: &[Seller]) -> Option<Price> {
    let unit = most(
        sellers
            .iter()
            .filter_map(|s| s.price.as_ref())
            .map(Price::unit),
    )?;
    let mut offers: BTreeMap<&str, Vec<&Price>> = BTreeMap::new();
    for Seller { seller, price, .. } in sellers {
        if let Some(price) = price.as_ref().filter(|price| price.unit() == unit) {
            // They come in the order of their prices.
            offers.entry(seller).or_default().push(price);
        }
    }
    let mut prices: Vec<&Price> = offers.values().map(|own| own[own.len() / 2]).collect();
    prices.sort_by(|a, b| a.compare(b));
    prices.get(prices.len() / 2).map(|price| (*price).clone())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Rows of the two catalogues, as they come out of the import on 30 December.
    fn market(models_dev: &str, litellm: &str) -> Vec<Model> {
        let rows = crate::import(models_dev, litellm, "2026-12-30T12:00:00Z");
        models(&rows.expect("both are JSON objects"))
    }

    fn named<'a>(models: &'a [Model], name: &str) -> &'a Model {
        let found = models.iter().find(|m| m.name == name);
        found.unwrap_or_else(|| {
            let names: Vec<&str> = models.iter().map(|m| m.name.as_str()).collect();
            panic!("no {name} in {names:?}")
        })
    }

    fn tokens(read: &str, written: &str) -> Option<Price> {
        Some(Price::Tokens {
            read: read.into(),
            written: written.into(),
            read_again: None,
        })
    }

    fn each(amount: &str, unit: &str) -> Option<Price> {
        Some(Price::Each {
            amount: amount.into(),
            unit: unit.into(),
        })
    }

    const MODELS_DEV: &str = r#"{
        "acme": {"doc": "https://acme.example/models", "models": {
            "big-2": {"canonical_model_id": "acme/big-2", "tool_call": true,
                "modalities": {"input": ["text", "image"], "output": ["text"]},
                "limit": {"context": 1000}, "cost": {"input": 4, "output": 20}},
            "big-2-fast": {"canonical_model_id": "acme/big-2",
                "modalities": {"input": ["text"], "output": ["text"]},
                "cost": {"input": 8, "output": 40}},
            "gone-1": {"canonical_model_id": "acme/gone-1", "status": "deprecated",
                "cost": {"input": 1, "output": 1}}}},
        "resale": {"models": {
            "acme/Big-2:free": {"modalities": {"input": ["text"], "output": ["image", "text"]},
                "cost": {"input": 0, "output": 0}},
            "acme/big.2": {"canonical_model_id": "acme/big-2",
                "modalities": {"input": ["text"], "output": ["image", "text"]},
                "cost": {"input": 0.9, "output": 4.5}},
            "open/small": {"canonical_model_id": "open/small", "limit": {"context": 0},
                "cost": {"input": 1, "output": 2}}}},
        "third": {"models": {
            "small": {"canonical_model_id": "open/small", "cost": {"input": 1, "output": 3}}}},
        "fourth": {"models": {
            "small": {"canonical_model_id": "open/small", "cost": {"input": 9, "output": 90}}}}
    }"#;

    #[test]
    fn the_offers_of_a_model_come_together_and_the_makers_word_counts() {
        let models = market(MODELS_DEV, "{}");
        let big = named(&models, "acme/big-2");
        assert_eq!(big.reads, ["image", "text"]);
        assert_eq!(big.writes, ["text"], "resellers claim more");
        assert_eq!((big.tools, big.context_tokens), (Some(true), Some(1000)));
        // Of what the maker sells under this name, the plain one.
        assert_eq!((&big.price, big.price_by_maker), (&tokens("4", "20"), true));
        let sellers: Vec<(&str, &str)> = big
            .sellers
            .iter()
            .map(|s| (s.seller.as_str(), s.model.as_str()))
            .collect();
        // The cheapest first; what costs nothing, or keeps silent about it, last.
        assert_eq!(
            sellers,
            [
                ("resale", "acme/big.2"),
                ("acme", "big-2"),
                ("acme", "big-2-fast"),
                ("resale", "acme/Big-2:free"),
            ]
        );
        assert_eq!(big.sellers[3].price, None);
        let page = big.sellers[1].page.as_deref();
        assert_eq!(page, Some("https://acme.example/models"));
        // What is withdrawn can no longer be had.
        assert!(!models.iter().any(|m| m.name.contains("gone")));
    }

    #[test]
    fn a_model_its_maker_does_not_sell_costs_what_the_seller_in_the_middle_asks() {
        let models = market(MODELS_DEV, "{}");
        let small = named(&models, "open/small");
        assert_eq!(
            (&small.price, small.price_by_maker),
            (&tokens("1", "3"), false)
        );
        assert_eq!(small.context_tokens, None, "0 is no size");
        // However many regions a cloud sells it in, it is one seller.
        let offer = r#"{"litellm_provider": "bedrock", "mode": "chat",
            "input_cost_per_token": 5e-07, "output_cost_per_token": 5e-07}"#;
        let regions = ["ap", "eu", "us"].map(|r| format!(r#""{r}.open.small-v1:0": {offer}"#));
        let models = market(MODELS_DEV, &format!("{{{}}}", regions.join(",")));
        let small = named(&models, "open/small");
        assert_eq!((small.sellers.len(), &small.price), (6, &tokens("1", "3")));
    }

    #[test]
    fn pictures_films_and_speech_cost_by_the_piece() {
        let litellm = r#"{
            "fal_ai/flux/text-to-image": {"litellm_provider": "fal_ai", "mode": "image_generation",
                "output_cost_per_image": 0.04, "output_cost_per_image_4K": {"note": "a table"}},
            "fal_ai/imagen/text-to-image": {"litellm_provider": "fal_ai",
                "mode": "image_generation", "output_cost_per_pixel": 2e-08},
            "fal_ai/film": {"litellm_provider": "fal_ai", "mode": "video_generation",
                "output_cost_per_second": 0.094, "output_cost_per_second_1080p": 0.2},
            "film-2": {"litellm_provider": "openai", "mode": "video_generation",
                "output_cost_per_video_per_second": 0.3},
            "sizes": {"litellm_provider": "xai", "mode": "image_generation",
                "input_cost_per_image": 0.002, "output_cost_per_image_1K": 0.05,
                "output_cost_per_image_2K": 0.07},
            "by-token": {"litellm_provider": "openai", "mode": "image_generation",
                "input_cost_per_token": 2e-06, "output_cost_per_image_token": 8e-06},
            "both": {"litellm_provider": "gemini", "mode": "chat", "input_cost_per_token": 1e-06,
                "output_cost_per_token": 3e-06, "output_cost_per_image_token": 3e-05,
                "supported_output_modalities": ["text", "image"]},
            "voice": {"litellm_provider": "openai", "mode": "audio_speech",
                "input_cost_per_character": 1.5e-05},
            "ears": {"litellm_provider": "deepgram", "mode": "audio_transcription",
                "input_cost_per_second": 0.0001, "output_cost_per_second": 0},
            "chat": {"litellm_provider": "openai", "mode": "chat", "input_cost_per_query": 0.01,
                "input_cost_per_token": 1e-06, "output_cost_per_token": 2e-06},
            "old-voice": {"litellm_provider": "openai", "mode": "audio_speech",
                "input_cost_per_character": 1e-06, "deprecation_date": "2026-12-30"},
            "next-voice": {"litellm_provider": "openai", "mode": "audio_speech",
                "input_cost_per_character": 1e-06, "deprecation_date": "2026-12-31"}
        }"#;
        let models = market("{}", litellm);
        let price = |name: &str| named(&models, name).price.clone();
        // Two models, though their names end alike.
        assert_eq!(price("flux/text-to-image"), each("0.04", "picture"));
        assert_eq!(price("imagen/text-to-image"), each("0.02", "megapixel"));
        assert_eq!(price("film"), each("0.094", "second"));
        assert_eq!(price("film-2"), each("0.3", "second"));
        assert_eq!(
            price("sizes"),
            each("0.05", "picture"),
            "not that of a read one"
        );
        assert_eq!(price("by-token"), tokens("2", "8"), "of picture tokens");
        assert_eq!(price("both"), tokens("1", "3"), "it writes text as well");
        assert_eq!(price("voice"), each("15", "million characters"));
        assert_eq!(price("ears"), each("0.0001", "second"));
        assert_eq!(price("chat"), tokens("1", "2"));
        assert_eq!(named(&models, "film").writes, ["video"]);
        assert!(!models.iter().any(|m| m.name == "old-voice"));
        assert!(models.iter().any(|m| m.name == "next-voice"));
    }

    #[test]
    fn what_is_read_again_costs_less_where_the_seller_says_so() {
        let price = |cache_read: &str| {
            let models_dev = format!(
                r#"{{"acme": {{"models": {{"big": {{"canonical_model_id": "acme/big",
                    "cost": {{"input": 4, "output": 20{cache_read}}}}}}}}}}}"#
            );
            named(&market(&models_dev, "{}"), "acme/big").price.clone()
        };
        let cost = |price: Option<Price>| price.unwrap().of_tokens(1_000, 10_000, 100).unwrap();
        // 0.004 read, 0.002 written, and ten thousand tokens at a tenth of the price or in full.
        assert!((cost(price(r#", "cache_read": 0.4"#)) - 0.010).abs() < 1e-12);
        assert!((cost(price("")) - 0.046).abs() < 1e-12);
        assert_eq!(price(r#", "cache_read": 0"#), price(""), "0 says nothing");
        assert_eq!(each("0.04", "picture").unwrap().of_tokens(1, 1, 1), None);
    }

    #[test]
    fn an_embedding_model_makes_vectors_though_models_dev_says_text() {
        let text = r#""modalities": {"input": ["text"], "output": ["text"]}"#;
        let models_dev = format!(
            r#"{{"openai": {{"models": {{
                "embed-3": {{"canonical_model_id": "openai/embed-3", {text}}},
                "chat-3": {{"canonical_model_id": "openai/chat-3", {text}}}}}}},
            "resale": {{"models": {{
                "embed-3": {{"canonical_model_id": "openai/embed-3", {text}}}}}}}}}"#
        );
        let litellm = r#"{"embed-3": {"litellm_provider": "openai", "mode": "embedding"}}"#;
        let models = market(&models_dev, litellm);
        assert_eq!(named(&models, "openai/embed-3").writes, ["embedding"]);
        assert_eq!(named(&models, "openai/chat-3").writes, ["text"]);
    }

    #[test]
    fn an_offer_without_the_shared_name_joins_only_a_model_of_the_same_end() {
        let litellm = r#"{
            "azure/big-2": {"litellm_provider": "azure", "mode": "chat",
                "input_cost_per_token": 5e-06, "output_cost_per_token": 2.5e-05},
            "azure/big-2-turbo": {"litellm_provider": "azure", "mode": "chat"},
            "sample": {"litellm_provider": "azure", "mode": "chat", "deprecation_date": "soon"},
            "azure/twice": {"litellm_provider": "azure", "mode": "chat",
                "deprecation_date": "2026-01-01"},
            "twice": {"litellm_provider": "azure", "mode": "chat"}
        }"#;
        let models = market(MODELS_DEV, litellm);
        let sells = |name: &str| {
            let sellers = named(&models, name).sellers.iter();
            sellers.filter(|s| s.seller == "azure").count()
        };
        assert_eq!(sells("acme/big-2"), 1);
        assert_eq!(sells("big-2-turbo"), 1);
        assert_eq!(sells("sample"), 1, "no day, so nothing is withdrawn");
        assert_eq!(sells("twice"), 1, "one of its two entries still stands");
        // The maker in front may be an address, or a part of the name.
        let clouds = r#"{"a": {"models": {
            "x": {"canonical_model_id": "one/two-v3"}, "y": {"canonical_model_id": "six/v3"},
            "eu.one.two-v3-v1:0": {}, "two.v3": {}}}}"#;
        let models = market(clouds, "{}");
        let sellers: Vec<usize> = models.iter().map(|m| m.sellers.len()).collect();
        assert_eq!(
            (named(&models, "one/two-v3").sellers.len(), sellers),
            (3, vec![3, 1])
        );
        // Two models of the same end: nobody can tell which of them is meant.
        let twins = r#"{"a": {"models": {
            "x": {"canonical_model_id": "one/twin"}, "y": {"canonical_model_id": "two/twin"},
            "z/twin": {}}}}"#;
        let models = market(twins, "{}");
        let names: Vec<&str> = models.iter().map(|m| m.name.as_str()).collect();
        assert_eq!(names, ["one/twin", "two/twin", "z/twin"]);
    }

    #[test]
    fn the_end_of_a_name_is_compared_without_punctuation() {
        for name in [
            "openrouter/anthropic/claude-opus-5.5:free",
            "Claude-Opus-5-5",
            "claude_opus_5.5",
        ] {
            assert_eq!(tail(name), "claudeopus55");
        }
        assert_eq!((tail("a/é-1"), tail("")), ("é1".into(), String::new()));
    }

    #[test]
    fn what_a_cloud_writes_around_a_name_is_no_part_of_it() {
        for name in [
            "bedrock/eu-west-1/eu.anthropic.claude-opus-5-5-v1:0",
            "vertex_ai/claude-opus-5-5@default",
            "accounts/fireworks/models/claude-opus-5p5",
        ] {
            assert_eq!(tail_in_a_cloud(name), "claudeopus55", "{name}");
        }
        for (name, end) in [
            ("a/é-1", "é1"),
            ("", ""),
            (".", ""),
            ("a.", ""),
            // What only looks like an address or a mark stays: these are other models.
            ("gpt-5.4", "gpt54"),
            ("moonshotai.kimi-k2.5", "kimik25"),
            ("voyage-v2", "voyagev2"),
            ("voyage-v2:free", "voyagev2"),
            ("film-720p", "film720p"),
            ("7p-b", "7pb"),
        ] {
            assert_eq!(tail_in_a_cloud(name), end, "{name}");
        }
    }
}

//! Products, variants, sizes, stores: shared helpers used by the pipeline and the API.

use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use sqlx::{PgConnection, PgPool};
use utoipa::ToSchema;
use uuid::Uuid;

/// How prices of a product are compared: NOK/kg, NOK/l or NOK/piece.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum UnitKind {
    Weight,
    Volume,
    Piece,
}

impl UnitKind {
    pub fn as_str(self) -> &'static str {
        match self {
            UnitKind::Weight => "weight",
            UnitKind::Volume => "volume",
            UnitKind::Piece => "piece",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "weight" => Some(UnitKind::Weight),
            "volume" => Some(UnitKind::Volume),
            "piece" => Some(UnitKind::Piece),
            _ => None,
        }
    }

    /// Base unit symbol: kg, l or pcs.
    pub fn base_unit(self) -> &'static str {
        match self {
            UnitKind::Weight => "kg",
            UnitKind::Volume => "l",
            UnitKind::Piece => "pcs",
        }
    }
}

/// Converts a pack size like (500, "g") to (0.5, Weight).
pub fn to_base_size(value: f64, unit: &str) -> Option<(Decimal, UnitKind)> {
    if !(value.is_finite() && value > 0.0) {
        return None;
    }
    let (factor, kind) = match unit.trim().to_lowercase().as_str() {
        "g" | "gr" | "gram" => (0.001, UnitKind::Weight),
        "kg" => (1.0, UnitKind::Weight),
        "ml" => (0.001, UnitKind::Volume),
        "cl" => (0.01, UnitKind::Volume),
        "dl" => (0.1, UnitKind::Volume),
        "l" | "ltr" | "liter" => (1.0, UnitKind::Volume),
        "pcs" | "stk" | "pk" | "pack" => (1.0, UnitKind::Piece),
        _ => return None,
    };
    let base = Decimal::try_from(value * factor).ok()?.round_dp(4).normalize();
    (base > Decimal::ZERO).then_some((base, kind))
}

/// Human label for a variant size: "500 g", "1,5 l", "12 stk", or "løsvekt" for loose.
pub fn size_label(size: Option<Decimal>, kind: UnitKind) -> String {
    let Some(size) = size else { return "løsvekt".to_string() };
    let fmt = |d: Decimal| d.normalize().to_string().replace('.', ",");
    match kind {
        UnitKind::Weight if size < Decimal::ONE => format!("{} g", fmt(size * Decimal::from(1000))),
        UnitKind::Weight => format!("{} kg", fmt(size)),
        UnitKind::Volume if size < Decimal::ONE => format!("{} ml", fmt(size * Decimal::from(1000))),
        UnitKind::Volume => format!("{} l", fmt(size)),
        UnitKind::Piece => format!("{} stk", fmt(size)),
    }
}

/// Total amount bought (kg / l / pcs) and price per unit for a receipt line.
pub fn price_per_unit(
    quantity: Decimal,
    quantity_unit: &str,
    total_price: Decimal,
    variant_size: Option<Decimal>,
    kind: UnitKind,
) -> Option<(Decimal, Decimal)> {
    let measured = matches!((quantity_unit, kind), ("kg", UnitKind::Weight) | ("l", UnitKind::Volume));
    let amount = if measured {
        quantity
    } else if quantity_unit == "pcs" {
        match (variant_size, kind) {
            (Some(size), _) => quantity * size,
            (None, UnitKind::Piece) => quantity,
            (None, _) => return None,
        }
    } else {
        return None;
    };
    if amount <= Decimal::ZERO || total_price <= Decimal::ZERO {
        return None;
    }
    Some((amount.round_dp(4), (total_price / amount).round_dp(4)))
}

/// Normalized form of a receipt line text, used as key for learned mappings.
pub fn normalize_key(raw: &str) -> String {
    raw.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase()
}

/// The product a variant belongs to.
pub async fn variant_product(db: &mut PgConnection, variant_id: Uuid) -> sqlx::Result<Option<Uuid>> {
    sqlx::query_scalar("SELECT product_id FROM product_variants WHERE id = $1")
    .bind(variant_id)
    .fetch_optional(db)
    .await
}

/// Finds a product by exact (case-insensitive) name + brand, or creates it with the given tags.
pub async fn find_or_create_product(
    db: &mut PgConnection,
    name: &str,
    brand: Option<&str>,
    kind: UnitKind,
    tag_slugs: &[String],
) -> sqlx::Result<Uuid> {
    let existing: Option<Uuid> = sqlx::query_scalar(
        "SELECT id FROM products
         WHERE lower(name) = lower($1) AND coalesce(lower(brand), '') = coalesce(lower($2), '')
         LIMIT 1",
    )
    .bind(name)
    .bind(brand)
    .fetch_optional(&mut *db)
    .await?;
    if let Some(id) = existing {
        return Ok(id);
    }
    let id = Uuid::new_v4();
    sqlx::query("INSERT INTO products (id, name, brand, unit_kind) VALUES ($1, $2, $3, $4)")
        .bind(id)
        .bind(name)
        .bind(brand)
        .bind(kind.as_str())
        .execute(&mut *db)
        .await?;
    set_tags_by_slug(db, id, tag_slugs).await?;
    Ok(id)
}

pub async fn set_tags_by_slug(db: &mut PgConnection, product_id: Uuid, slugs: &[String]) -> sqlx::Result<()> {
    sqlx::query(
        "INSERT INTO product_tags (product_id, tag_id)
         SELECT $1, id FROM tags WHERE slug = ANY($2)
         ON CONFLICT DO NOTHING",
    )
    .bind(product_id)
    .bind(slugs)
    .execute(db)
    .await?;
    Ok(())
}

/// Finds or creates the variant of `product_id` with the given size (base units; None = loose).
pub async fn find_or_create_variant(
    db: &mut PgConnection,
    product_id: Uuid,
    size: Option<Decimal>,
) -> sqlx::Result<Uuid> {
    let kind: String = sqlx::query_scalar("SELECT unit_kind FROM products WHERE id = $1")
        .bind(product_id)
        .fetch_one(&mut *db)
        .await?;
    let kind = UnitKind::parse(&kind).unwrap_or(UnitKind::Piece);
    let id: Uuid = sqlx::query_scalar(
        "INSERT INTO product_variants (id, product_id, size_value, label) VALUES ($1, $2, $3, $4)
         ON CONFLICT (product_id, size_value) DO UPDATE SET label = product_variants.label
         RETURNING id",
    )
    .bind(Uuid::new_v4())
    .bind(product_id)
    .bind(size)
    .bind(size_label(size, kind))
    .fetch_one(db)
    .await?;
    Ok(id)
}

/// Links a receipt line to a product (and variant, if the size is known) and computes its unit price.
pub async fn link_line(
    db: &mut PgConnection,
    line_id: Uuid,
    product_id: Uuid,
    variant_id: Option<Uuid>,
    source: &str,
    confidence: f32,
) -> sqlx::Result<()> {
    let (quantity, quantity_unit, total_price): (Decimal, String, Decimal) =
        sqlx::query_as("SELECT quantity, quantity_unit, total_price FROM receipt_lines WHERE id = $1")
            .bind(line_id)
            .fetch_one(&mut *db)
            .await?;
    let (size, kind): (Option<Decimal>, String) = match variant_id {
        Some(v) => sqlx::query_as(
            "SELECT v.size_value, p.unit_kind FROM product_variants v JOIN products p ON p.id = v.product_id WHERE v.id = $1",
        )
        .bind(v)
        .fetch_one(&mut *db)
        .await?,
        None => (
            None,
            sqlx::query_scalar("SELECT unit_kind FROM products WHERE id = $1")
                .bind(product_id)
                .fetch_one(&mut *db)
                .await?,
        ),
    };
    let kind = UnitKind::parse(&kind).unwrap_or(UnitKind::Piece);
    // Without a variant we only know the amount if the line itself was measured (kg / l) or counted pieces.
    let ppu = if variant_id.is_some() || quantity_unit != "pcs" || kind == UnitKind::Piece {
        price_per_unit(quantity, &quantity_unit, total_price, size, kind)
    } else {
        None
    };
    sqlx::query(
        "UPDATE receipt_lines SET product_id = $2, variant_id = $3, normalized_amount = $4, price_per_unit = $5,
             match_source = $6, match_confidence = $7, needs_review = FALSE, review_reason = NULL
         WHERE id = $1",
    )
    .bind(line_id)
    .bind(product_id)
    .bind(variant_id)
    .bind(ppu.map(|p| p.0))
    .bind(ppu.map(|p| p.1))
    .bind(source)
    .bind(confidence)
    .execute(db)
    .await?;
    Ok(())
}

/// Remembers that `raw_text` at `chain_id` means `variant_id`.
pub async fn remember_mapping(
    db: &mut PgConnection,
    chain_id: Option<Uuid>,
    raw_text: &str,
    variant_id: Uuid,
    confirmed: bool,
) -> sqlx::Result<()> {
    sqlx::query(
        "INSERT INTO line_mappings (id, chain_id, raw_key, variant_id, confirmed)
         VALUES ($1, $2, $3, $4, $5)
         ON CONFLICT (chain_id, raw_key) DO UPDATE
           SET variant_id = CASE WHEN line_mappings.confirmed AND NOT EXCLUDED.confirmed
                                 THEN line_mappings.variant_id ELSE EXCLUDED.variant_id END,
               confirmed = line_mappings.confirmed OR EXCLUDED.confirmed",
    )
    .bind(Uuid::new_v4())
    .bind(chain_id)
    .bind(normalize_key(raw_text))
    .bind(variant_id)
    .bind(confirmed)
    .execute(db)
    .await?;
    Ok(())
}

/// Matches a chain from free text (chain name or store name printed on the receipt).
pub async fn find_chain(db: &PgPool, texts: &[Option<&str>]) -> sqlx::Result<Option<Uuid>> {
    let chains: Vec<(Uuid, String, Vec<String>)> =
        sqlx::query_as("SELECT id, name, aliases FROM chains").fetch_all(db).await?;
    // Longest alias first, so "coop extra" wins over "extra".
    let mut candidates: Vec<(Uuid, String)> = chains
        .into_iter()
        .flat_map(|(id, name, aliases)| {
            std::iter::once((id, name.to_lowercase())).chain(aliases.into_iter().map(move |a| (id, a.to_lowercase())))
        })
        .collect();
    candidates.sort_by_key(|(_, a)| std::cmp::Reverse(a.len()));
    for text in texts.iter().flatten() {
        let t = format!(" {} ", text.to_lowercase());
        for (id, alias) in &candidates {
            if t.contains(&format!(" {alias} ")) || t.trim() == alias {
                return Ok(Some(*id));
            }
        }
    }
    Ok(None)
}

/// Finds or creates the store a receipt was printed by. Returns (store_id, chain_id).
pub async fn resolve_store(
    db: &PgPool,
    store_name: Option<&str>,
    chain: Option<&str>,
    address: Option<&str>,
    org_number: Option<&str>,
) -> sqlx::Result<(Option<Uuid>, Option<Uuid>)> {
    let org: Option<String> = org_number
        .map(|o| o.chars().filter(char::is_ascii_digit).collect::<String>())
        .filter(|o| o.len() == 9);
    if let Some(org) = &org {
        let found: Option<(Uuid, Option<Uuid>)> =
            sqlx::query_as("SELECT id, chain_id FROM stores WHERE org_number = $1 LIMIT 1")
                .bind(org)
                .fetch_optional(db)
                .await?;
        if let Some(found) = found {
            return Ok((Some(found.0), found.1));
        }
    }

    let chain_id = find_chain(db, &[chain, store_name]).await?;
    let name = store_name
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(title_case)
        .or_else(|| chain.map(|c| c.trim().to_string()).filter(|c| !c.is_empty()));
    let Some(name) = name else { return Ok((None, chain_id)) };

    let found: Option<Uuid> = sqlx::query_scalar(
        "SELECT id FROM stores WHERE lower(name) = lower($1) AND chain_id IS NOT DISTINCT FROM $2 LIMIT 1",
    )
    .bind(&name)
    .bind(chain_id)
    .fetch_optional(db)
    .await?;
    if let Some(id) = found {
        return Ok((Some(id), chain_id));
    }
    let id = Uuid::new_v4();
    sqlx::query("INSERT INTO stores (id, chain_id, name, address, org_number) VALUES ($1, $2, $3, $4, $5)")
        .bind(id)
        .bind(chain_id)
        .bind(&name)
        .bind(address.map(str::trim).filter(|a| !a.is_empty()))
        .bind(org)
        .execute(db)
        .await?;
    Ok((Some(id), chain_id))
}

/// "KIWI MAJORSTUEN" -> "Kiwi Majorstuen". Leaves mixed-case text alone.
pub fn title_case(s: &str) -> String {
    if s.chars().any(|c| c.is_lowercase()) {
        return s.to_string();
    }
    s.split_whitespace()
        .map(|w| {
            let mut c = w.chars();
            match c.next() {
                Some(f) => f.to_uppercase().collect::<String>() + &c.as_str().to_lowercase(),
                None => String::new(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use rust_decimal_macros::dec;

    #[test]
    fn converts_sizes() {
        assert_eq!(to_base_size(500.0, "g"), Some((dec!(0.5), UnitKind::Weight)));
        assert_eq!(to_base_size(1.5, "L"), Some((dec!(1.5), UnitKind::Volume)));
        assert_eq!(to_base_size(33.0, "cl"), Some((dec!(0.33), UnitKind::Volume)));
        assert_eq!(to_base_size(12.0, "stk"), Some((dec!(12), UnitKind::Piece)));
        assert_eq!(to_base_size(0.0, "g"), None);
        assert_eq!(to_base_size(1.0, "furlong"), None);
    }

    #[test]
    fn labels() {
        assert_eq!(size_label(Some(dec!(0.5)), UnitKind::Weight), "500 g");
        assert_eq!(size_label(Some(dec!(1.5)), UnitKind::Volume), "1,5 l");
        assert_eq!(size_label(Some(dec!(12)), UnitKind::Piece), "12 stk");
        assert_eq!(size_label(None, UnitKind::Weight), "løsvekt");
    }

    #[test]
    fn unit_prices() {
        // 2 x Jarlsberg 700 g for 258 kr -> 1.4 kg, 184.2857 kr/kg
        assert_eq!(
            price_per_unit(dec!(2), "pcs", dec!(258), Some(dec!(0.7)), UnitKind::Weight),
            Some((dec!(1.4), dec!(184.2857)))
        );
        // Loose bananas, weighed
        assert_eq!(
            price_per_unit(dec!(0.834), "kg", dec!(24.94), None, UnitKind::Weight),
            Some((dec!(0.834), dec!(29.9041))),
        );
        // Unknown size, counted -> no unit price
        assert_eq!(price_per_unit(dec!(1), "pcs", dec!(59.9), None, UnitKind::Weight), None);
    }

    #[test]
    fn keys_and_names() {
        assert_eq!(normalize_key("  JARLSBERG   27% 1KG "), "jarlsberg 27% 1kg");
        assert_eq!(title_case("KIWI MAJORSTUEN"), "Kiwi Majorstuen");
        assert_eq!(title_case("Rema 1000 Grünerløkka"), "Rema 1000 Grünerløkka");
    }
}

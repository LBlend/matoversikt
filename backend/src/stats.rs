//! Pure statistics helpers (no database), unit tested.

use std::collections::{BTreeMap, HashMap};

use uuid::Uuid;

/// Average price per unit and spend of one item (variant or product) in one month.
#[derive(Debug, Clone)]
pub struct MonthlyPrice {
    pub month: String, // "2026-01"
    pub key: Uuid,
    pub price: f64,
    pub spend: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct IndexPoint {
    pub month: String,
    pub index: f64,
    /// Items whose price could be compared with an earlier purchase this month.
    pub observations: usize,
}

/// Personal price index (base 100 at the first month).
///
/// For every month, each item bought is compared with the price it had the last time it was bought.
/// The month's change is the spend-weighted geometric mean of those ratios, and changes are chained.
/// Months without comparable purchases carry the previous value forward.
pub fn price_index(rows: &[MonthlyPrice]) -> Vec<IndexPoint> {
    let mut months: BTreeMap<&str, Vec<&MonthlyPrice>> = BTreeMap::new();
    let mut weight: HashMap<Uuid, f64> = HashMap::new();
    for r in rows {
        months.entry(&r.month).or_default().push(r);
        *weight.entry(r.key).or_default() += r.spend;
    }

    let mut last_price: HashMap<Uuid, f64> = HashMap::new();
    let mut index = 100.0;
    let mut out = Vec::new();
    for (month, items) in months {
        let (mut sum_w, mut sum_wlog, mut n) = (0.0, 0.0, 0);
        for item in &items {
            if let Some(prev) = last_price.get(&item.key)
                && *prev > 0.0
                && item.price > 0.0
            {
                let w = weight.get(&item.key).copied().unwrap_or(0.0).max(1e-9);
                sum_w += w;
                sum_wlog += w * (item.price / prev).ln();
                n += 1;
            }
        }
        if n > 0 {
            index *= (sum_wlog / sum_w).exp();
        }
        for item in &items {
            last_price.insert(item.key, item.price);
        }
        out.push(IndexPoint { month: month.to_string(), index, observations: n });
    }
    out
}

/// Geometric mean of price ratios b/a, as a percentage difference (positive = b is more expensive).
pub fn basket_difference_pct(pairs: &[(f64, f64)]) -> Option<f64> {
    let logs: Vec<f64> = pairs
        .iter()
        .filter(|(a, b)| *a > 0.0 && *b > 0.0)
        .map(|(a, b)| (b / a).ln())
        .collect();
    if logs.is_empty() {
        return None;
    }
    Some(((logs.iter().sum::<f64>() / logs.len() as f64).exp() - 1.0) * 100.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(month: &str, key: Uuid, price: f64, spend: f64) -> MonthlyPrice {
        MonthlyPrice { month: month.into(), key, price, spend }
    }

    #[test]
    fn index_tracks_price_changes() {
        let (milk, cheese) = (Uuid::new_v4(), Uuid::new_v4());
        let rows = vec![
            row("2026-01", milk, 20.0, 100.0),
            row("2026-01", cheese, 100.0, 100.0),
            // February: milk +10 %, cheese not bought
            row("2026-02", milk, 22.0, 100.0),
            // March: nothing bought
            // April: cheese +10 % compared with January
            row("2026-04", cheese, 110.0, 100.0),
        ];
        let idx = price_index(&rows);
        assert_eq!(idx.len(), 3);
        assert_eq!(idx[0].index, 100.0);
        assert_eq!(idx[0].observations, 0);
        assert!((idx[1].index - 110.0).abs() < 1e-9);
        assert!((idx[2].index - 121.0).abs() < 1e-9);
    }

    #[test]
    fn basket_difference() {
        assert_eq!(basket_difference_pct(&[]), None);
        let d = basket_difference_pct(&[(10.0, 11.0), (20.0, 22.0)]).unwrap();
        assert!((d - 10.0).abs() < 1e-9);
        // +10 % and -10 % roughly cancel out (geometric mean)
        let d = basket_difference_pct(&[(10.0, 11.0), (11.0, 10.0)]).unwrap();
        assert!(d.abs() < 1e-9);
    }
}

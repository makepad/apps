use crate::{rates::Money, BoardFacts, Rates};
use std::collections::BTreeMap;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Figure {
    pub micros: i128,
    pub currency: String,
    pub source: String,
    pub date: String,
}

impl Figure {
    pub fn display(&self) -> String {
        let fraction = format!("{:06}", self.micros % 1_000_000);
        let digits = fraction.trim_end_matches('0').len().max(2);
        format!("{} {}.{}", self.currency, self.micros / 1_000_000, &fraction[..digits])
    }
}

#[derive(Clone, Debug)]
pub struct Run {
    pub boards: i64,
    pub setup: Figure,
    pub each: Figure,
    pub surcharges: Vec<(String, Figure)>,
    pub totals: Vec<Figure>,
    /// Subtotals divided by the board count, rounded to the nearest millionth.
    pub per_board: Vec<Figure>,
}

#[derive(Clone, Debug)]
pub struct Estimate {
    pub header: &'static str,
    pub excludes: &'static str,
    pub selected: Result<Run, String>,
    pub comparisons: Vec<(i64, Result<Run, String>)>,
}

pub fn estimate_board(facts: &BoardFacts, rates: &Rates, boards: i64) -> Estimate {
    let run = |boards: i64| {
        if boards <= 0 { return Err("the board quantity must be positive".into()); }
        if facts.area2_nm2 <= 0 { return Err("the board has no outline area".into()); }
        let bracket = rates.prices.iter().filter(|p| p.layers == i64::from(facts.layers)
            && facts.area2_nm2 <= i128::from(p.max_mm2) * 2_000_000_000_000)
            .map(|p| p.max_mm2).min();
        let price = rates.prices.iter().filter(|p| p.layers == i64::from(facts.layers)
            && Some(p.max_mm2) == bracket && p.min_boards <= boards).max_by_key(|p| p.min_boards)
            .ok_or_else(|| format!("{} has no rate for this board at quantity {boards}", rates.name))?;
        let figure = |currency: &str, micros| Figure { micros, currency: currency.into(), source: rates.name.clone(), date: rates.date.clone() };
        let amount = |m: &Money| figure(&m.currency, i128::from(m.micros));
        let setup = amount(&rates.setup);
        let each = amount(&price.each);
        let mut sums = BTreeMap::<String, i128>::new();
        sums.insert(each.currency.clone(), each.micros * i128::from(boards));
        *sums.entry(setup.currency.clone()).or_default() += setup.micros;
        let mut surcharges = Vec::new();
        for rule in rates.surcharges.iter().filter(|r| r.when.matches(facts)) {
            let fee = amount(&rule.fee);
            *sums.entry(fee.currency.clone()).or_default() += fee.micros;
            surcharges.push((rule.name.clone(), fee));
        }
        Ok(Run { boards, setup, each, surcharges,
            totals: sums.iter().map(|(c, n)| figure(c, *n)).collect(),
            per_board: sums.iter().map(|(c, n)| figure(c, (n + i128::from(boards / 2)) / i128::from(boards))).collect() })
    };
    Estimate {
        header: "Estimate, not a quote",
        excludes: "Board fabrication only. Parts and assembly are not estimated. Shipping, duty and tax are excluded.",
        selected: run(boards),
        comparisons: [1, 10, 50].into_iter().filter(|q| *q != boards).map(|q| (q, run(q))).collect(),
    }
}

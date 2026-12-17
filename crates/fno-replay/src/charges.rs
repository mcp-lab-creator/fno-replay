//! Brokerage, taxes and exchange fees on NSE index option trades.
//!
//! # What is charged
//!
//! On every executed order (a fill):
//!
//! | Charge | On | Side |
//! |---|---|---|
//! | Brokerage | flat per executed order (default ₹20) | both |
//! | Exchange charge (transaction charge + NSE IPFT contribution) | premium turnover | both |
//! | SEBI turnover fee | premium turnover (₹10 per crore) | both |
//! | STT (securities transaction tax) | premium turnover | sell only |
//! | Stamp duty | premium turnover (0.003%) | buy only |
//! | GST, 18% | brokerage + exchange charge + SEBI fee | — |
//!
//! "Premium turnover" is price × quantity of the fill.
//!
//! # Rates by date (NSE index options)
//!
//! | From | Exchange charge (incl. IPFT) | STT on sell |
//! |---|---|---|
//! | 2023-04-01 | 0.0505% (0.05% + IPFT ₹50/crore) | 0.0625% |
//! | 2024-04-01 | 0.05% (0.0495% + IPFT ₹50/crore) | 0.0625% |
//! | 2024-10-01 | 0.03553% (₹3,553/crore) | 0.1% |
//! | 2026-04-01 | 0.03553% (₹3,553/crore) | 0.15% |
//!
//! SEBI fee ₹10/crore, stamp duty 0.003% and GST 18% are the same throughout.
//! Sessions before 2023-04-01 have no rate table: the replay then reports
//! `charges_included: false` rather than guess.
//!
//! **Sources and status** (checked 2026-12-17):
//!
//! * **From 2024-10-01, exchange charge: from NSE.** Circular NSE/FA/73061
//!   (27 Feb 2026) shows equity options at ₹3,503 transaction charge + ₹50
//!   IPFT = ₹3,553 per crore each side since NSE/FA/64323 (Oct 2024), and
//!   ₹3,552.99 + ₹0.01 = the same ₹3,553 from 1 March 2026.
//! * **STT: from NSE.** Circular NSE/FATAX/73524 (31 Mar 2026): option sales
//!   0.15% from 1 April 2026, 0.10% up to 31 March 2026.
//! * **Before 2024-10-01, exchange charge: typical broker rate.** NSE then
//!   charged brokers by monthly volume slab (NSE/FA/56129, 24 Mar 2023:
//!   ₹50 per lakh in the first slab, IPFT raised to ₹50 per crore from
//!   1 April 2023), so what clients paid depended on the broker. The table
//!   uses the first-slab rate brokers commonly passed on (0.05%, then
//!   0.0495% from April 2024) plus IPFT.
//! * **Not yet checked against a real contract note.** If your broker's
//!   figures differ, pass your own with [`ChargeModel::Custom`].
//!
//! # Rounding
//!
//! All arithmetic is exact integers. Charges are worked out on the **day's
//! totals**, as on a contract note:
//!
//! * STT is rounded to the nearest rupee (as the STT Rules require);
//! * every other charge is rounded to the nearest paisa;
//! * GST is 18% of the rounded brokerage + exchange charge + SEBI fee.
//!
//! Halves round up. Each [`Fill`](crate::Fill) also carries its own share of
//! charges, rounded to paise, for explaining single trades; because of
//! rounding, the shares can differ from the day total by a few paise.
//!
//! # Not modelled
//!
//! Options held to expiry are not settled: STT on exercise, and the
//! brokerage on exercised contracts, are not charged. Positions still open
//! at the end of the replay carry no exit charges.

use std::fmt;

use crate::price::Price;
use crate::strategy::Side;
use crate::time::Date;

/// Parts per billion: 0.03553% is `355_300`, 0.1% is `1_000_000`.
const PPB: i128 = 1_000_000_000;

/// Charge rates as fractions of premium turnover, in parts per billion.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ChargeRates {
    /// The first trading date these rates apply to.
    pub effective_from: Date,
    /// Exchange transaction charge including NSE's IPFT contribution, both
    /// sides. 0.03553% = `355_300`.
    pub exchange_ppb: u64,
    /// SEBI turnover fee, both sides. ₹10 per crore = `1_000`.
    pub sebi_ppb: u64,
    /// STT on the sell side. 0.1% = `1_000_000`.
    pub stt_sell_ppb: u64,
    /// Stamp duty on the buy side. 0.003% = `30_000`.
    pub stamp_buy_ppb: u64,
    /// GST percent on brokerage + exchange charge + SEBI fee.
    pub gst_percent: u32,
}

impl ChargeRates {
    /// Published rates for NSE index options on `date`, or `None` for dates
    /// before 2023-04-01, which this table does not cover.
    pub fn nse_index_options(date: Date) -> Option<ChargeRates> {
        // (from, exchange charge, STT on sell), newest last.
        const TABLE: [((i32, u32, u32), u64, u64); 4] = [
            ((2023, 4, 1), 505_000, 625_000),
            ((2024, 4, 1), 500_000, 625_000),
            ((2024, 10, 1), 355_300, 1_000_000),
            ((2026, 4, 1), 355_300, 1_500_000),
        ];
        TABLE
            .iter()
            .map(|&((y, m, d), exchange_ppb, stt_sell_ppb)| {
                let from = Date::from_ymd(y, m, d).expect("valid table date");
                (from, exchange_ppb, stt_sell_ppb)
            })
            .rfind(|&(from, _, _)| from <= date)
            .map(|(effective_from, exchange_ppb, stt_sell_ppb)| ChargeRates {
                effective_from,
                exchange_ppb,
                sebi_ppb: 1_000,
                stt_sell_ppb,
                stamp_buy_ppb: 30_000,
                gst_percent: 18,
            })
    }
}

/// How the replay charges for trades.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ChargeModel {
    /// Published NSE index option rates for the session date (see the
    /// [module docs](self)), plus a flat brokerage per executed order.
    NseIndexOptions {
        /// Brokerage per executed order, e.g. ₹20.
        brokerage_per_order: Price,
    },
    /// Your own rates, for example copied from your broker's contract note.
    Custom {
        /// The rates to use, whatever the session date.
        rates: ChargeRates,
        /// Brokerage per executed order.
        brokerage_per_order: Price,
    },
    /// No charges. Results then report `charges_included: false`.
    None,
}

impl Default for ChargeModel {
    /// NSE index option rates with ₹20 brokerage per executed order.
    fn default() -> ChargeModel {
        ChargeModel::NseIndexOptions {
            brokerage_per_order: Price::from_rupees(20),
        }
    }
}

impl ChargeModel {
    /// The rates and brokerage this model uses on `date`, if any.
    pub fn resolve(self, date: Date) -> Option<(ChargeRates, Price)> {
        match self {
            ChargeModel::NseIndexOptions {
                brokerage_per_order,
            } => ChargeRates::nse_index_options(date).map(|r| (r, brokerage_per_order)),
            ChargeModel::Custom {
                rates,
                brokerage_per_order,
            } => Some((rates, brokerage_per_order)),
            ChargeModel::None => None,
        }
    }
}

/// Charges split by type.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Charges {
    /// Broker's fee.
    pub brokerage: Price,
    /// Exchange transaction charge, including NSE's IPFT contribution.
    pub exchange: Price,
    /// SEBI turnover fee.
    pub sebi: Price,
    /// Securities transaction tax.
    pub stt: Price,
    /// Stamp duty.
    pub stamp: Price,
    /// GST on brokerage, exchange charge and SEBI fee.
    pub gst: Price,
}

impl Charges {
    /// Sum of every charge.
    pub fn total(&self) -> Price {
        self.brokerage + self.exchange + self.sebi + self.stt + self.stamp + self.gst
    }
}

impl fmt::Display for Charges {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{} (brokerage {}, exchange {}, SEBI {}, STT {}, stamp {}, GST {})",
            self.total(),
            self.brokerage,
            self.exchange,
            self.sebi,
            self.stt,
            self.stamp,
            self.gst
        )
    }
}

/// Rounds `numerator / denominator` to the nearest whole number, halves up.
/// Both are non-negative here.
fn round_div(numerator: i128, denominator: i128) -> i64 {
    i64::try_from((numerator + denominator / 2) / denominator).expect("charge fits in i64")
}

/// Running totals for one session.
#[derive(Clone, Debug)]
pub(crate) struct ChargeMeter {
    rates: Option<(ChargeRates, Price)>,
    orders: u32,
    buy_turnover: i128,
    sell_turnover: i128,
}

impl ChargeMeter {
    pub(crate) fn new(model: ChargeModel, date: Date) -> ChargeMeter {
        ChargeMeter {
            rates: model.resolve(date),
            orders: 0,
            buy_turnover: 0,
            sell_turnover: 0,
        }
    }

    pub(crate) fn rates(&self) -> Option<ChargeRates> {
        self.rates.map(|(r, _)| r)
    }

    pub(crate) fn brokerage_per_order(&self) -> Option<Price> {
        self.rates.map(|(_, b)| b)
    }

    /// Records one executed order and returns its own share of charges.
    pub(crate) fn record(&mut self, side: Side, turnover: Price) -> Price {
        self.orders += 1;
        let t = i128::from(turnover.paise());
        match side {
            Side::Buy => self.buy_turnover += t,
            Side::Sell => self.sell_turnover += t,
        }
        let (buy, sell) = match side {
            Side::Buy => (t, 0),
            Side::Sell => (0, t),
        };
        self.compute(1, buy, sell, false).total()
    }

    /// The day's charges so far, rounded as on a contract note.
    pub(crate) fn total(&self) -> Charges {
        self.compute(self.orders, self.buy_turnover, self.sell_turnover, true)
    }

    fn compute(&self, orders: u32, buy: i128, sell: i128, stt_to_rupee: bool) -> Charges {
        let Some((r, brokerage_per_order)) = self.rates else {
            return Charges::default();
        };
        let paise = |turnover: i128, ppb: u64| round_div(turnover * i128::from(ppb), PPB);
        let brokerage = brokerage_per_order.times(orders);
        let exchange = Price::from_paise(paise(buy + sell, r.exchange_ppb));
        let sebi = Price::from_paise(paise(buy + sell, r.sebi_ppb));
        let stt = if stt_to_rupee {
            Price::from_paise(round_div(sell * i128::from(r.stt_sell_ppb), PPB * 100) * 100)
        } else {
            Price::from_paise(paise(sell, r.stt_sell_ppb))
        };
        let stamp = Price::from_paise(paise(buy, r.stamp_buy_ppb));
        let gst_base = i128::from((brokerage + exchange + sebi).paise());
        let gst = Price::from_paise(round_div(gst_base * i128::from(r.gst_percent), 100));
        Charges {
            brokerage,
            exchange,
            sebi,
            stt,
            stamp,
            gst,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(y: i32, m: u32, day: u32) -> Date {
        Date::from_ymd(y, m, day).unwrap()
    }

    #[test]
    fn rates_follow_the_date() {
        assert_eq!(ChargeRates::nse_index_options(d(2023, 3, 31)), None);
        let r = |date| ChargeRates::nse_index_options(date).unwrap();
        assert_eq!(r(d(2023, 4, 1)).exchange_ppb, 505_000);
        assert_eq!(r(d(2024, 3, 31)).stt_sell_ppb, 625_000);
        assert_eq!(r(d(2024, 4, 1)).exchange_ppb, 500_000);
        assert_eq!(r(d(2024, 9, 30)).stt_sell_ppb, 625_000);
        assert_eq!(r(d(2024, 10, 1)).stt_sell_ppb, 1_000_000);
        assert_eq!(r(d(2024, 10, 1)).exchange_ppb, 355_300);
        assert_eq!(r(d(2025, 11, 24)).exchange_ppb, 355_300);
        assert_eq!(r(d(2026, 3, 2)).exchange_ppb, 355_300);
        assert_eq!(r(d(2026, 3, 31)).stt_sell_ppb, 1_000_000);
        assert_eq!(r(d(2026, 4, 1)).stt_sell_ppb, 1_500_000);
        assert_eq!(r(d(2026, 4, 1)).effective_from, d(2026, 4, 1));
    }

    #[test]
    fn worked_example_round_trip() {
        // Buy 75 @ 120.00, sell 75 @ 108.20 on 2025-11-24.
        let mut m = ChargeMeter::new(ChargeModel::default(), d(2025, 11, 24));
        m.record(Side::Buy, Price::from_rupees(9_000));
        m.record(Side::Sell, Price::from_rupees(8_115));
        let c = m.total();
        // Turnover 17,115.00.
        assert_eq!(c.brokerage, Price::from_rupees(40));
        assert_eq!(c.exchange, Price::from_paise(608)); // 17115 x 0.03553% = 6.0810
        assert_eq!(c.sebi, Price::from_paise(2)); // 17115 x 0.0001% = 0.0171
        assert_eq!(c.stt, Price::from_rupees(8)); // 8115 x 0.1% = 8.115 -> 8
        assert_eq!(c.stamp, Price::from_paise(27)); // 9000 x 0.003% = 0.27
        assert_eq!(c.gst, Price::from_paise(830)); // 18% of 46.10 = 8.298
        assert_eq!(c.total(), Price::from_paise(6267));
    }

    #[test]
    fn stt_rounds_to_the_nearest_rupee_halves_up() {
        let mut m = ChargeMeter::new(ChargeModel::default(), d(2025, 11, 24));
        m.record(Side::Sell, Price::from_paise(850_000)); // 8,500 x 0.1% = 8.50 -> 9
        assert_eq!(m.total().stt, Price::from_rupees(9));
        let mut m = ChargeMeter::new(ChargeModel::default(), d(2025, 11, 24));
        m.record(Side::Sell, Price::from_paise(849_900)); // 8.499 -> 8
        assert_eq!(m.total().stt, Price::from_rupees(8));
    }

    #[test]
    fn no_rates_means_no_charges() {
        let mut m = ChargeMeter::new(ChargeModel::default(), d(2022, 6, 1));
        assert_eq!(m.record(Side::Buy, Price::from_rupees(9_000)), Price::ZERO);
        assert_eq!(m.total(), Charges::default());
        assert!(m.rates().is_none());
        let m = ChargeMeter::new(ChargeModel::None, d(2025, 11, 24));
        assert!(m.rates().is_none());
    }
}

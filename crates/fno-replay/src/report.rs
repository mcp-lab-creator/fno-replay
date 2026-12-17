//! Fingerprints and the JSON report for a [`ReplayResult`].

use std::fmt::Write as _;

use crate::fingerprint::{Fingerprint, Fnv};
use crate::price::Price;
use crate::replay::ReplayResult;
use crate::strategy::{CancelReason, ExitLevel, OrderStatus, Side};
use crate::time::Timestamp;

impl ReplayResult {
    /// A stable digest of the outcome: date, steps, every order and its
    /// status, every fill, and the headline numbers. Identical inputs give an
    /// identical fingerprint on every machine.
    pub fn fingerprint(&self) -> Fingerprint {
        let mut h = Fnv::new();
        h.i64(i64::from(self.session_date.days_since_epoch()));
        h.u64(u64::from(self.steps));
        h.u64(u64::from(self.completed));
        h.i64(self.config.starting_cash.paise());
        h.u64(u64::from(self.config.slippage_ticks));
        h.u64(u64::from(self.config.max_wait_bars));
        h.u64(self.orders.len() as u64);
        for o in &self.orders {
            h.u64(o.id.0);
            h.i64(o.submitted_at.secs_since_epoch_ist());
            h.str(&o.instrument.to_string());
            h.str(side(o.side));
            h.u64(u64::from(o.quantity));
            h.str(&exit_text(o.stop_loss));
            h.str(&exit_text(o.target));
            h.str(&status_text(&o.status));
        }
        h.u64(self.fills.len() as u64);
        for f in &self.fills {
            h.u64(f.order.0);
            h.i64(f.time.secs_since_epoch_ist());
            h.str(&f.instrument.to_string());
            h.str(side(f.side));
            h.u64(u64::from(f.quantity));
            h.i64(f.price.paise());
            h.i64(f.reference_price.paise());
            h.str(f.reason.code());
        }
        let s = &self.summary;
        for p in [
            s.ending_cash,
            s.realised_pnl,
            s.unrealised_pnl,
            s.ending_equity,
            s.max_drawdown,
        ] {
            h.i64(p.paise());
        }
        h.finish()
    }

    /// The whole result as JSON, for tools and AI agents.
    ///
    /// Money is written as **strings** in rupees with exactly two decimals
    /// (e.g. `"120.05"`), so no reader turns it into floating point by
    /// accident. Times are `YYYY-MM-DD HH:MM:SS` in IST.
    pub fn to_json(&self) -> String {
        let s = &self.summary;
        let mut j = String::new();
        j.push('{');
        kv_str(&mut j, "engine", "fno-replay");
        kv_str(&mut j, "engine_version", env!("CARGO_PKG_VERSION"));
        kv_str(&mut j, "session_date", &self.session_date.to_string());
        kv_raw(&mut j, "steps", &self.steps.to_string());
        kv_raw(&mut j, "completed", bool_text(self.completed));
        kv_str(&mut j, "fingerprint", &self.fingerprint().to_string());

        key(&mut j, "config");
        j.push('{');
        kv_money(&mut j, "starting_cash", self.config.starting_cash);
        kv_raw(
            &mut j,
            "slippage_ticks",
            &self.config.slippage_ticks.to_string(),
        );
        kv_raw(
            &mut j,
            "max_wait_bars",
            &self.config.max_wait_bars.to_string(),
        );
        end_obj(&mut j);

        key(&mut j, "summary");
        j.push('{');
        kv_money(&mut j, "starting_cash", s.starting_cash);
        kv_money(&mut j, "ending_cash", s.ending_cash);
        kv_money(&mut j, "realised_pnl", s.realised_pnl);
        kv_money(&mut j, "unrealised_pnl", s.unrealised_pnl);
        kv_money(&mut j, "ending_equity", s.ending_equity);
        kv_money(&mut j, "max_drawdown", s.max_drawdown);
        kv_opt_time(&mut j, "max_drawdown_at", s.max_drawdown_at);
        kv_raw(&mut j, "orders", &s.orders.to_string());
        kv_raw(&mut j, "fills", &s.fills.to_string());
        kv_raw(&mut j, "charges_included", bool_text(s.charges_included));
        end_obj(&mut j);

        key(&mut j, "orders");
        j.push('[');
        for o in &self.orders {
            j.push('{');
            kv_raw(&mut j, "id", &o.id.0.to_string());
            kv_str(&mut j, "submitted_at", &o.submitted_at.to_string());
            kv_str(&mut j, "instrument", &o.instrument.to_string());
            kv_str(&mut j, "side", side(o.side));
            kv_raw(&mut j, "quantity", &o.quantity.to_string());
            kv_opt_str(&mut j, "stop_loss", o.stop_loss.map(|e| exit_text(Some(e))));
            kv_opt_str(&mut j, "target", o.target.map(|e| exit_text(Some(e))));
            let (status, why) = match &o.status {
                OrderStatus::Pending => ("pending", None),
                OrderStatus::Filled => ("filled", None),
                OrderStatus::Cancelled(r) => ("cancelled", Some(r.to_string())),
            };
            kv_str(&mut j, "status", status);
            kv_opt_str(&mut j, "cancel_reason", why);
            end_obj(&mut j);
        }
        end_arr(&mut j);

        key(&mut j, "fills");
        j.push('[');
        for f in &self.fills {
            j.push('{');
            kv_raw(&mut j, "order", &f.order.0.to_string());
            kv_str(&mut j, "time", &f.time.to_string());
            kv_str(&mut j, "instrument", &f.instrument.to_string());
            kv_str(&mut j, "side", side(f.side));
            kv_raw(&mut j, "quantity", &f.quantity.to_string());
            kv_money(&mut j, "price", f.price);
            kv_money(&mut j, "reference_price", f.reference_price);
            kv_money(&mut j, "slippage", f.slippage);
            kv_str(&mut j, "reason", f.reason.code());
            kv_str(&mut j, "explanation", f.reason.explanation());
            end_obj(&mut j);
        }
        end_arr(&mut j);

        key(&mut j, "positions");
        j.push('[');
        for p in &self.positions {
            j.push('{');
            kv_str(&mut j, "instrument", &p.instrument.to_string());
            kv_raw(&mut j, "quantity", &p.quantity.to_string());
            kv_money(&mut j, "average_price", p.average_price);
            kv_money(&mut j, "cost", p.cost);
            kv_money(&mut j, "mark_price", p.mark_price);
            kv_money(&mut j, "unrealised_pnl", p.unrealised_pnl);
            kv_money(&mut j, "realised_pnl", p.realised_pnl);
            end_obj(&mut j);
        }
        end_arr(&mut j);

        key(&mut j, "equity_curve");
        j.push('[');
        for (t, e) in &self.equity_curve {
            j.push('{');
            kv_str(&mut j, "time", &t.to_string());
            kv_money(&mut j, "equity", *e);
            end_obj(&mut j);
        }
        end_arr(&mut j);

        key(&mut j, "warnings");
        j.push('[');
        for w in &self.warnings {
            push_json_str(&mut j, &w.to_string());
            j.push(',');
        }
        end_arr(&mut j);

        end_obj(&mut j);
        j.pop(); // no comma after the outermost object
        j
    }
}

fn side(s: Side) -> &'static str {
    match s {
        Side::Buy => "BUY",
        Side::Sell => "SELL",
    }
}

fn exit_text(e: Option<ExitLevel>) -> String {
    match e {
        None => String::new(),
        Some(ExitLevel::Percent(p)) => format!("{p}%"),
        Some(ExitLevel::Price(p)) => p.to_string(),
    }
}

fn status_text(s: &OrderStatus) -> String {
    match s {
        OrderStatus::Pending => "pending".into(),
        OrderStatus::Filled => "filled".into(),
        OrderStatus::Cancelled(r) => format!(
            "cancelled:{}",
            match r {
                CancelReason::NoTrade { .. } => "no_trade",
                CancelReason::InsufficientCash { .. } => "insufficient_cash",
                CancelReason::PositionClosed => "position_closed",
                CancelReason::SessionEndedWithoutPrice => "session_ended_without_price",
            }
        ),
    }
}

fn bool_text(b: bool) -> &'static str {
    if b {
        "true"
    } else {
        "false"
    }
}

fn push_json_str(j: &mut String, s: &str) {
    j.push('"');
    for c in s.chars() {
        match c {
            '"' => j.push_str("\\\""),
            '\\' => j.push_str("\\\\"),
            '\n' => j.push_str("\\n"),
            '\r' => j.push_str("\\r"),
            '\t' => j.push_str("\\t"),
            c if u32::from(c) < 0x20 => {
                let _ = write!(j, "\\u{:04x}", u32::from(c));
            }
            c => j.push(c),
        }
    }
    j.push('"');
}

fn key(j: &mut String, k: &str) {
    push_json_str(j, k);
    j.push(':');
}

fn kv_raw(j: &mut String, k: &str, v: &str) {
    key(j, k);
    j.push_str(v);
    j.push(',');
}

fn kv_str(j: &mut String, k: &str, v: &str) {
    key(j, k);
    push_json_str(j, v);
    j.push(',');
}

fn kv_opt_str(j: &mut String, k: &str, v: Option<String>) {
    match v {
        Some(v) => kv_str(j, k, &v),
        None => kv_raw(j, k, "null"),
    }
}

fn kv_money(j: &mut String, k: &str, v: Price) {
    kv_str(j, k, &v.to_string());
}

fn kv_opt_time(j: &mut String, k: &str, v: Option<Timestamp>) {
    kv_opt_str(j, k, v.map(|t| t.to_string()));
}

/// Closes an object, dropping a trailing comma.
fn end_obj(j: &mut String) {
    if j.ends_with(',') {
        j.pop();
    }
    j.push('}');
    j.push(',');
}

/// Closes an array, dropping a trailing comma.
fn end_arr(j: &mut String) {
    if j.ends_with(',') {
        j.pop();
    }
    j.push(']');
    j.push(',');
}

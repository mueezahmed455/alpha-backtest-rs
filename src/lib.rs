use std::error::Error;
use std::fmt;
use std::fs;
use std::ops::Range;
use std::path::Path;

const COST_TOL: f64 = 1e-9;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BacktestError(String);

impl BacktestError {
    fn new(msg: impl Into<String>) -> Self {
        Self(msg.into())
    }
}

impl fmt::Display for BacktestError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl Error for BacktestError {}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Bar {
    pub ts: i64,
    pub open: f64,
    pub high: f64,
    pub low: f64,
    pub close: f64,
    pub volume: f64,
    pub spread_bps: f64,
}

pub fn load_csv(path: impl AsRef<Path>) -> Result<Vec<Bar>, BacktestError> {
    let content = fs::read_to_string(path.as_ref())
        .map_err(|e| BacktestError::new(format!("failed to read CSV: {e}")))?;
    parse_csv(&content)
}

pub fn parse_csv(input: &str) -> Result<Vec<Bar>, BacktestError> {
    let mut bars = Vec::new();
    let mut saw_content = false;

    for (line_idx, raw_line) in input.lines().enumerate() {
        let line = raw_line.trim();
        if line.is_empty() {
            continue;
        }
        let line_no = line_idx + 1;

        if !saw_content {
            saw_content = true;
            if is_header_row(line) {
                continue;
            }
        }

        let fields: Vec<&str> = line.split(',').map(str::trim).collect();
        if fields.len() != 7 {
            return Err(BacktestError::new(format!(
                "line {line_no}: expected 7 columns, got {}",
                fields.len()
            )));
        }

        let ts = fields[0]
            .parse::<i64>()
            .map_err(|e| BacktestError::new(format!("line {line_no}: invalid ts: {e}")))?;
        let open = parse_f64(fields[1], line_no, "open")?;
        let high = parse_f64(fields[2], line_no, "high")?;
        let low = parse_f64(fields[3], line_no, "low")?;
        let close = parse_f64(fields[4], line_no, "close")?;
        let volume = parse_f64(fields[5], line_no, "volume")?;
        let spread_bps = parse_f64(fields[6], line_no, "spread_bps")?;

        let bar = Bar {
            ts,
            open,
            high,
            low,
            close,
            volume,
            spread_bps,
        };
        let prev_ts = bars.last().map(|b: &Bar| b.ts);
        validate_bar(&bar, prev_ts, line_no)?;
        bars.push(bar);
    }

    if bars.is_empty() {
        return Err(BacktestError::new("CSV contains no bar rows"));
    }
    Ok(bars)
}

fn is_header_row(line: &str) -> bool {
    const EXPECTED: [&str; 7] = ["ts", "open", "high", "low", "close", "volume", "spread_bps"];
    let mut cols = line.split(',').map(str::trim);
    EXPECTED
        .iter()
        .all(|exp| cols.next().is_some_and(|got| got.eq_ignore_ascii_case(exp)))
        && cols.next().is_none()
}

fn parse_f64(raw: &str, line_no: usize, field: &str) -> Result<f64, BacktestError> {
    let val = raw
        .parse::<f64>()
        .map_err(|e| BacktestError::new(format!("line {line_no}: invalid {field}: {e}")))?;
    if !val.is_finite() {
        return Err(BacktestError::new(format!(
            "line {line_no}: {field} must be finite"
        )));
    }
    Ok(val)
}

fn validate_bar(bar: &Bar, prev_ts: Option<i64>, pos: usize) -> Result<(), BacktestError> {
    if let Some(prev) = prev_ts
        && bar.ts <= prev
    {
        return Err(BacktestError::new(format!(
            "row {pos}: non-monotonic timestamp {} <= {}",
            bar.ts, prev
        )));
    }
    for (name, price) in [
        ("open", bar.open),
        ("high", bar.high),
        ("low", bar.low),
        ("close", bar.close),
    ] {
        if !price.is_finite() || price <= 0.0 {
            return Err(BacktestError::new(format!(
                "row {pos}: {name} must be positive and finite, got {price}"
            )));
        }
    }
    if bar.high < bar.low {
        return Err(BacktestError::new(format!(
            "row {pos}: high ({}) < low ({})",
            bar.high, bar.low
        )));
    }
    if bar.open < bar.low || bar.open > bar.high || bar.close < bar.low || bar.close > bar.high {
        return Err(BacktestError::new(format!(
            "row {pos}: OHLC envelope violated (L={}, O={}, C={}, H={})",
            bar.low, bar.open, bar.close, bar.high
        )));
    }
    if !bar.volume.is_finite() || bar.volume < 0.0 {
        return Err(BacktestError::new(format!(
            "row {pos}: volume must be non-negative and finite, got {}",
            bar.volume
        )));
    }
    if !bar.spread_bps.is_finite() || bar.spread_bps < 0.0 {
        return Err(BacktestError::new(format!(
            "row {pos}: spread_bps must be non-negative and finite, got {}",
            bar.spread_bps
        )));
    }
    Ok(())
}

pub fn validate_bars(bars: &[Bar]) -> Result<(), BacktestError> {
    if bars.is_empty() {
        return Err(BacktestError::new("bars slice must not be empty"));
    }
    let mut prev_ts = None;
    for (idx, bar) in bars.iter().enumerate() {
        validate_bar(bar, prev_ts, idx + 1)?;
        prev_ts = Some(bar.ts);
    }
    Ok(())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OrderType {
    Maker,
    Taker,
}

#[derive(Debug, Clone, Copy)]
pub struct BacktestConfig {
    pub initial_equity: f64,
    pub qty: f64,
    pub slippage_bps: f64,
    pub maker_fee_bps: f64,
    pub taker_fee_bps: f64,
    pub order_type: OrderType,
    pub periods_per_year: f64,
}

impl Default for BacktestConfig {
    fn default() -> Self {
        Self {
            initial_equity: 100_000.0,
            qty: 1.0,
            slippage_bps: 1.0,
            maker_fee_bps: 1.0,
            taker_fee_bps: 4.0,
            order_type: OrderType::Taker,
            periods_per_year: 252.0,
        }
    }
}

impl BacktestConfig {
    pub fn fee_bps(&self) -> f64 {
        match self.order_type {
            OrderType::Maker => self.maker_fee_bps,
            OrderType::Taker => self.taker_fee_bps,
        }
    }

    fn validate(&self) -> Result<(), BacktestError> {
        if !self.initial_equity.is_finite() || self.initial_equity <= 0.0 {
            return Err(BacktestError::new("initial_equity must be positive and finite"));
        }
        if !self.qty.is_finite() || self.qty <= 0.0 {
            return Err(BacktestError::new("qty must be positive and finite"));
        }
        if !self.periods_per_year.is_finite() || self.periods_per_year <= 0.0 {
            return Err(BacktestError::new(
                "periods_per_year must be positive and finite",
            ));
        }
        for (name, val) in [
            ("slippage_bps", self.slippage_bps),
            ("maker_fee_bps", self.maker_fee_bps),
            ("taker_fee_bps", self.taker_fee_bps),
        ] {
            if !val.is_finite() || val < 0.0 {
                return Err(BacktestError::new(format!(
                    "{name} must be non-negative and finite"
                )));
            }
        }
        Ok(())
    }
}

/// Strategy observes one bar at close and returns target side in {-1, 0, 1}.
/// Passing only the current bar enforces causality at the type level.
pub trait Strategy {
    fn on_bar(&mut self, bar: &Bar) -> i8;
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Trade {
    pub entry_ts: i64,
    pub exit_ts: i64,
    pub side: i8,
    pub entry_price: f64,
    pub exit_price: f64,
    pub gross_pnl: f64,
    pub fee_drag: f64,
    pub slippage_drag: f64,
    pub net_pnl: f64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Metrics {
    pub total_return: f64,
    pub sharpe: f64,
    pub sortino: f64,
    pub profit_factor: f64,
    pub max_drawdown: f64,
    pub win_rate: f64,
    pub total_trades: usize,
    pub total_fee_drag: f64,
    pub total_slippage_drag: f64,
}

#[derive(Debug, Clone)]
pub struct BacktestResult {
    pub trades: Vec<Trade>,
    pub equity_curve: Vec<f64>,
    pub metrics: Metrics,
}

#[derive(Debug, Clone, Copy)]
struct OpenPosition {
    entry_ts: i64,
    side: i8,
    entry_mid: f64,
    entry_price: f64,
    entry_slippage_drag: f64,
    entry_fee: f64,
}

pub struct Backtester {
    config: BacktestConfig,
}

impl Backtester {
    pub fn new(config: BacktestConfig) -> Result<Self, BacktestError> {
        config.validate()?;
        Ok(Self { config })
    }

    pub fn run(
        &self,
        bars: &[Bar],
        strategy: &mut impl Strategy,
    ) -> Result<BacktestResult, BacktestError> {
        validate_bars(bars)?;

        let qty = self.config.qty;
        let fee_rate = self.config.fee_bps() / 10_000.0;
        let mut cash_equity = self.config.initial_equity;
        let mut position: Option<OpenPosition> = None;
        let mut pending_signal: Option<i8> = None;
        let mut trades = Vec::new();
        let mut equity_curve = Vec::with_capacity(bars.len());

        for bar in bars {
            // Execute prior bar's signal strictly at this bar's open (zero lookahead).
            if let Some(target) = pending_signal.take() {
                let current_side = position.map_or(0, |p| p.side);
                if target != current_side {
                    if let Some(pos) = position.take() {
                        let trade = self.close_position(pos, bar, qty, fee_rate)?;
                        cash_equity +=
                            pos.side as f64 * (trade.exit_price - pos.entry_price) * qty
                                - (trade.fee_drag - pos.entry_fee);
                        trades.push(trade);
                    }
                    if target != 0 {
                        let pos = self.open_position(target, bar, qty, fee_rate);
                        cash_equity -= pos.entry_fee;
                        position = Some(pos);
                    }
                }
            }

            let unrealized = position.map_or(0.0, |p| p.side as f64 * (bar.close - p.entry_price) * qty);
            equity_curve.push(cash_equity + unrealized);

            let signal = strategy.on_bar(bar);
            if !matches!(signal, -1..=1) {
                return Err(BacktestError::new(format!(
                    "strategy emitted invalid signal {signal}; expected -1, 0, or 1"
                )));
            }
            pending_signal = Some(signal);
        }

        let metrics = compute_metrics(
            &equity_curve,
            &trades,
            self.config.initial_equity,
            self.config.periods_per_year,
        );

        Ok(BacktestResult {
            trades,
            equity_curve,
            metrics,
        })
    }

    fn execution_fill(&self, mid: f64, is_buy: bool, spread_bps: f64, qty: f64) -> (f64, f64) {
        let adverse_bps = spread_bps * 0.5 + self.config.slippage_bps;
        let impact = mid * (adverse_bps / 10_000.0);
        let fill_price = if is_buy { mid + impact } else { mid - impact };
        (fill_price, impact * qty)
    }

    fn open_position(&self, side: i8, bar: &Bar, qty: f64, fee_rate: f64) -> OpenPosition {
        let (entry_price, entry_slippage_drag) =
            self.execution_fill(bar.open, side > 0, bar.spread_bps, qty);
        let entry_fee = entry_price * qty * fee_rate;
        OpenPosition {
            entry_ts: bar.ts,
            side,
            entry_mid: bar.open,
            entry_price,
            entry_slippage_drag,
            entry_fee,
        }
    }

    fn close_position(
        &self,
        pos: OpenPosition,
        bar: &Bar,
        qty: f64,
        fee_rate: f64,
    ) -> Result<Trade, BacktestError> {
        // Closing a long sells; closing a short buys.
        let (exit_price, exit_slippage_drag) =
            self.execution_fill(bar.open, pos.side < 0, bar.spread_bps, qty);
        let exit_fee = exit_price * qty * fee_rate;

        let s = pos.side as f64;
        let gross_pnl = s * (bar.open - pos.entry_mid) * qty;
        let slippage_drag = pos.entry_slippage_drag + exit_slippage_drag;
        let fee_drag = pos.entry_fee + exit_fee;
        let net_pnl = s * (exit_price - pos.entry_price) * qty - fee_drag;

        let attribution_err = (gross_pnl - fee_drag - slippage_drag - net_pnl).abs();
        if attribution_err > COST_TOL {
            return Err(BacktestError::new(format!(
                "cost attribution identity violated: |{gross_pnl} - {fee_drag} - {slippage_drag} - {net_pnl}| = {attribution_err} > {COST_TOL}"
            )));
        }

        Ok(Trade {
            entry_ts: pos.entry_ts,
            exit_ts: bar.ts,
            side: pos.side,
            entry_price: pos.entry_price,
            exit_price,
            gross_pnl,
            fee_drag,
            slippage_drag,
            net_pnl,
        })
    }
}

pub fn compute_metrics(
    equity_curve: &[f64],
    trades: &[Trade],
    initial_equity: f64,
    periods_per_year: f64,
) -> Metrics {
    let total_return = equity_curve
        .last()
        .map_or(0.0, |&end| (end - initial_equity) / initial_equity);

    let returns: Vec<f64> = equity_curve
        .windows(2)
        .map(|w| if w[0] > 0.0 { (w[1] - w[0]) / w[0] } else { 0.0 })
        .collect();

    let (sharpe, sortino) = if returns.len() >= 2 {
        let n = returns.len() as f64;
        let mean = returns.iter().sum::<f64>() / n;
        let var = returns.iter().map(|r| (r - mean).powi(2)).sum::<f64>() / (n - 1.0);
        let std = var.sqrt();
        let ann = periods_per_year.sqrt();
        let sharpe = if std > 0.0 { mean / std * ann } else { 0.0 };

        let downside_var = returns
            .iter()
            .map(|&r| r.min(0.0).powi(2))
            .sum::<f64>()
            / n;
        let downside_dev = downside_var.sqrt();
        let sortino = if downside_dev > 0.0 {
            mean / downside_dev * ann
        } else if mean > 0.0 {
            f64::INFINITY
        } else {
            0.0
        };
        (sharpe, sortino)
    } else {
        (0.0, 0.0)
    };

    let max_drawdown = max_drawdown_from_equity(initial_equity, equity_curve);

    let mut gross_profit = 0.0;
    let mut gross_loss = 0.0;
    let mut wins = 0usize;
    let mut total_fee_drag = 0.0;
    let mut total_slippage_drag = 0.0;
    for t in trades {
        if t.net_pnl > 0.0 {
            gross_profit += t.net_pnl;
            wins += 1;
        } else if t.net_pnl < 0.0 {
            gross_loss += -t.net_pnl;
        }
        total_fee_drag += t.fee_drag;
        total_slippage_drag += t.slippage_drag;
    }

    let profit_factor = if gross_loss > 0.0 {
        gross_profit / gross_loss
    } else if gross_profit > 0.0 {
        f64::INFINITY
    } else {
        0.0
    };
    let win_rate = if trades.is_empty() {
        0.0
    } else {
        wins as f64 / trades.len() as f64
    };

    Metrics {
        total_return,
        sharpe,
        sortino,
        profit_factor,
        max_drawdown,
        win_rate,
        total_trades: trades.len(),
        total_fee_drag,
        total_slippage_drag,
    }
}

fn max_drawdown_from_equity(initial_equity: f64, equity_curve: &[f64]) -> f64 {
    let mut peak = initial_equity;
    let mut max_dd = 0.0_f64;
    for &eq in equity_curve {
        if eq > peak {
            peak = eq;
        }
        if peak > 0.0 {
            let dd = (peak - eq.max(0.0)) / peak;
            if dd > max_dd {
                max_dd = dd;
            }
        }
    }
    max_dd
}

pub type WalkForwardSplit = (Range<usize>, Range<usize>);

pub fn walk_forward_splits(
    n_bars: usize,
    train_len: usize,
    test_len: usize,
    step: usize,
) -> Result<Vec<WalkForwardSplit>, BacktestError> {
    if train_len == 0 || test_len == 0 || step == 0 {
        return Err(BacktestError::new(
            "train_len, test_len, and step must all be > 0",
        ));
    }
    let mut splits = Vec::new();
    let mut start = 0usize;
    while let Some(train_end) = start.checked_add(train_len)
        && let Some(test_end) = train_end.checked_add(test_len)
        && test_end <= n_bars
    {
        let train = start..train_end;
        let test = train_end..test_end;
        splits.push((train, test));
        start = match start.checked_add(step) {
            Some(next) => next,
            None => break,
        };
    }
    Ok(splits)
}

/// Deterministic SplitMix64 PRNG for reproducible Fisher-Yates shuffles.
struct SplitMix64(u64);

impl SplitMix64 {
    fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    fn gen_range(&mut self, upper: usize) -> usize {
        (self.next_u64() as usize) % upper
    }
}

pub fn monte_carlo_drawdown(
    trade_net_pnls: &[f64],
    initial_equity: f64,
    trials: usize,
    seed: u64,
) -> Result<(f64, f64, f64), BacktestError> {
    if !initial_equity.is_finite() || initial_equity <= 0.0 {
        return Err(BacktestError::new("initial_equity must be positive and finite"));
    }
    if trials == 0 {
        return Err(BacktestError::new("trials must be > 0"));
    }
    if trade_net_pnls.iter().any(|p| !p.is_finite()) {
        return Err(BacktestError::new("trade_net_pnls must all be finite"));
    }
    if trade_net_pnls.is_empty() {
        return Ok((0.0, 0.0, 0.0));
    }

    let mut rng = SplitMix64(seed);
    let mut shuffled = trade_net_pnls.to_vec();
    let mut drawdowns = Vec::with_capacity(trials);

    for _ in 0..trials {
        for i in (1..shuffled.len()).rev() {
            let j = rng.gen_range(i + 1);
            shuffled.swap(i, j);
        }
        let mut eq = initial_equity;
        let mut peak = initial_equity;
        let mut max_dd = 0.0_f64;
        for &pnl in &shuffled {
            eq += pnl;
            if eq > peak {
                peak = eq;
            }
            let dd = (peak - eq.max(0.0)) / peak;
            if dd > max_dd {
                max_dd = dd;
            }
        }
        drawdowns.push(max_dd);
    }

    drawdowns.sort_by(f64::total_cmp);
    Ok((
        percentile(&drawdowns, 0.50),
        percentile(&drawdowns, 0.95),
        percentile(&drawdowns, 0.99),
    ))
}

fn percentile(sorted: &[f64], p: f64) -> f64 {
    let idx = ((p * (sorted.len() - 1) as f64).round() as usize).min(sorted.len() - 1);
    sorted[idx]
}

#[cfg(test)]
mod tests {
    use super::*;

    struct ScriptedStrategy {
        signals: Vec<i8>,
        idx: usize,
    }

    impl Strategy for ScriptedStrategy {
        fn on_bar(&mut self, _bar: &Bar) -> i8 {
            let sig = self.signals.get(self.idx).copied().unwrap_or(0);
            self.idx += 1;
            sig
        }
    }

    fn bar(ts: i64, open: f64, high: f64, low: f64, close: f64, spread_bps: f64) -> Bar {
        Bar {
            ts,
            open,
            high,
            low,
            close,
            volume: 100.0,
            spread_bps,
        }
    }

    #[test]
    fn csv_parses_valid_with_and_without_header() {
        let with_header = "\
ts,open,high,low,close,volume,spread_bps
1,100.0,105.0,99.0,102.0,1000.0,2.0
2,102.0,104.0,101.0,103.0,1200.0,2.5
";
        let no_header = "\
1,100.0,105.0,99.0,102.0,1000.0,2.0
2,102.0,104.0,101.0,103.0,1200.0,2.5
";
        assert_eq!(parse_csv(with_header).unwrap(), parse_csv(no_header).unwrap());
        assert_eq!(parse_csv(with_header).unwrap().len(), 2);
    }

    #[test]
    fn csv_rejects_invalid_rows() {
        let cases = [
            ("empty", ""),
            ("bad_cols", "1,100,105,99,102,1000"),
            ("non_monotonic_dup", "1,100,105,99,102,10,1\n1,100,105,99,102,10,1"),
            ("non_monotonic_back", "2,100,105,99,102,10,1\n1,100,105,99,102,10,1"),
            ("neg_price", "1,-100,105,99,102,10,1"),
            ("zero_price", "1,0,105,0,102,10,1"),
            ("high_lt_low", "1,100,98,99,99,10,1"),
            ("envelope_open", "1,110,105,99,102,10,1"),
            ("nan_value", "1,NaN,105,99,102,10,1"),
            ("neg_spread", "1,100,105,99,102,10,-1"),
        ];
        for (name, csv) in cases {
            assert!(parse_csv(csv).is_err(), "expected error for case {name}");
        }
    }

    #[test]
    fn zero_lookahead_fills_strictly_at_next_bar_open() {
        // Massive gap between bar 0 close (100) and bar 1 open (150),
        // and between bar 1 close (150) and bar 2 open (180).
        let bars = vec![
            bar(10, 99.0, 101.0, 98.0, 100.0, 4.0),
            bar(20, 150.0, 152.0, 149.0, 150.0, 4.0),
            bar(30, 180.0, 182.0, 179.0, 181.0, 4.0),
            bar(40, 200.0, 205.0, 199.0, 202.0, 4.0),
        ];
        // Signal +1 at bar 0 close -> enters at bar 1 open (150), never bar 0 close (100).
        // Signal 0 at bar 1 close -> exits at bar 2 open (180), never bar 1 close (150).
        // Signal +1 at bar 3 close (final bar) -> must NOT fill at bar 3 close.
        let mut strat = ScriptedStrategy {
            signals: vec![1, 0, 0, 1],
            idx: 0,
        };
        let cfg = BacktestConfig {
            initial_equity: 10_000.0,
            qty: 2.0,
            slippage_bps: 1.0,
            maker_fee_bps: 1.0,
            taker_fee_bps: 5.0,
            order_type: OrderType::Taker,
            periods_per_year: 252.0,
        };
        let res = Backtester::new(cfg).unwrap().run(&bars, &mut strat).unwrap();
        assert_eq!(res.trades.len(), 1);
        let t = res.trades[0];

        let adverse_bps = 4.0 * 0.5 + 1.0; // half-spread (2) + slippage (1) = 3 bps
        let expected_entry = 150.0 * (1.0 + adverse_bps / 10_000.0);
        let expected_exit = 180.0 * (1.0 - adverse_bps / 10_000.0);

        assert_eq!(t.entry_ts, 20);
        assert_eq!(t.exit_ts, 30);
        assert!((t.entry_price - expected_entry).abs() < 1e-12);
        assert!((t.exit_price - expected_exit).abs() < 1e-12);
        assert!((t.gross_pnl - (180.0 - 150.0) * 2.0).abs() < 1e-12);
    }

    #[test]
    fn cost_attribution_identity_long_short_and_maker_taker() {
        let bars = vec![
            bar(1, 100.0, 101.0, 99.0, 100.0, 2.0),
            bar(2, 100.0, 106.0, 99.0, 105.0, 2.0),
            bar(3, 110.0, 111.0, 109.0, 110.0, 6.0),
            bar(4, 95.0, 100.0, 94.0, 96.0, 4.0),
        ];
        // Bar 0 -> long at bar 1 open (100)
        // Bar 1 -> flip short at bar 2 open (110)
        // Bar 2 -> flatten at bar 3 open (95)
        for order_type in [OrderType::Maker, OrderType::Taker] {
            let mut strat = ScriptedStrategy {
                signals: vec![1, -1, 0, 0],
                idx: 0,
            };
            let cfg = BacktestConfig {
                initial_equity: 50_000.0,
                qty: 10.0,
                slippage_bps: 2.5,
                maker_fee_bps: 1.0,
                taker_fee_bps: 6.0,
                order_type,
                periods_per_year: 252.0,
            };
            let res = Backtester::new(cfg).unwrap().run(&bars, &mut strat).unwrap();
            assert_eq!(res.trades.len(), 2);
            assert_eq!(res.trades[0].side, 1);
            assert_eq!(res.trades[1].side, -1);

            let mut net_sum = 0.0;
            for t in &res.trades {
                assert!((t.gross_pnl - t.fee_drag - t.slippage_drag - t.net_pnl).abs() <= COST_TOL);
                net_sum += t.net_pnl;
            }
            let final_eq = *res.equity_curve.last().unwrap();
            assert!((final_eq - (cfg.initial_equity + net_sum)).abs() <= COST_TOL);
        }
    }

    #[test]
    fn metrics_math_on_known_sequences() {
        // Equity: 100 -> 110 (+10%), 110 -> 99 (-10%), 99 -> 108.9 (+10%)
        let equity = vec![100.0, 110.0, 99.0, 108.9];
        let trades = vec![
            Trade {
                entry_ts: 1,
                exit_ts: 2,
                side: 1,
                entry_price: 100.0,
                exit_price: 110.0,
                gross_pnl: 20.0,
                fee_drag: 1.0,
                slippage_drag: 1.0,
                net_pnl: 18.0,
            },
            Trade {
                entry_ts: 2,
                exit_ts: 3,
                side: 1,
                entry_price: 110.0,
                exit_price: 105.0,
                gross_pnl: -8.0,
                fee_drag: 0.5,
                slippage_drag: 0.5,
                net_pnl: -9.0,
            },
        ];
        let m = compute_metrics(&equity, &trades, 100.0, 252.0);
        assert!((m.total_return - 0.089).abs() < 1e-12);
        assert!((m.max_drawdown - 0.10).abs() < 1e-12); // (110 - 99) / 110
        assert!((m.profit_factor - 2.0).abs() < 1e-12); // 18 / 9
        assert!((m.win_rate - 0.5).abs() < 1e-12);
        assert!((m.total_fee_drag - 1.5).abs() < 1e-12);
        assert!((m.total_slippage_drag - 1.5).abs() < 1e-12);

        let returns = [0.10_f64, -0.10, 0.10];
        let mean = returns.iter().sum::<f64>() / 3.0;
        let var = returns.iter().map(|r| (r - mean).powi(2)).sum::<f64>() / 2.0;
        let expected_sharpe = mean / var.sqrt() * 252.0_f64.sqrt();
        let downside = (0.10_f64.powi(2) / 3.0).sqrt();
        let expected_sortino = mean / downside * 252.0_f64.sqrt();
        assert!((m.sharpe - expected_sharpe).abs() < 1e-12);
        assert!((m.sortino - expected_sortino).abs() < 1e-12);
    }

    #[test]
    fn walk_forward_preserves_non_leakage() {
        let splits = walk_forward_splits(20, 8, 4, 4).unwrap();
        assert_eq!(splits, vec![(0..8, 8..12), (4..12, 12..16), (8..16, 16..20)]);
        for (train, test) in &splits {
            assert!(train.end <= test.start);
        }
        assert!(walk_forward_splits(10, 8, 4, 2).unwrap().is_empty());
        assert!(walk_forward_splits(20, 0, 4, 2).is_err());
        assert!(walk_forward_splits(20, 8, 0, 2).is_err());
        assert!(walk_forward_splits(20, 8, 4, 0).is_err());
    }

    #[test]
    fn monte_carlo_is_deterministic_and_ordered() {
        let pnls = vec![120.0, -80.0, 200.0, -150.0, 50.0, -90.0, 175.0, -60.0];
        let a = monte_carlo_drawdown(&pnls, 1_000.0, 1_000, 42).unwrap();
        let b = monte_carlo_drawdown(&pnls, 1_000.0, 1_000, 42).unwrap();
        let c = monte_carlo_drawdown(&pnls, 1_000.0, 1_000, 99).unwrap();
        assert_eq!(a, b);
        assert!(a.0 <= a.1 && a.1 <= a.2);
        assert!(a.0 > 0.0);
        assert_ne!(a, c);
        assert_eq!(monte_carlo_drawdown(&[], 1_000.0, 100, 1).unwrap(), (0.0, 0.0, 0.0));
    }
}

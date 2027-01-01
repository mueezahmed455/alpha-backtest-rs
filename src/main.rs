use std::collections::VecDeque;

use alpha_backtest_rs::{
    BacktestConfig, Backtester, Bar, OrderType, Strategy, monte_carlo_drawdown, walk_forward_splits,
};

struct SmaCrossover {
    fast: usize,
    slow: usize,
    closes: VecDeque<f64>,
}

impl SmaCrossover {
    fn new(fast: usize, slow: usize) -> Self {
        Self {
            fast,
            slow,
            closes: VecDeque::with_capacity(slow),
        }
    }
}

impl Strategy for SmaCrossover {
    fn on_bar(&mut self, bar: &Bar) -> i8 {
        if self.closes.len() == self.slow {
            self.closes.pop_front();
        }
        self.closes.push_back(bar.close);
        if self.closes.len() < self.slow {
            return 0;
        }
        let slow_sma = self.closes.iter().sum::<f64>() / self.slow as f64;
        let fast_sma = self.closes.iter().rev().take(self.fast).sum::<f64>() / self.fast as f64;
        if fast_sma > slow_sma {
            1
        } else if fast_sma < slow_sma {
            -1
        } else {
            0
        }
    }
}

fn synthetic_bars(n: usize) -> Vec<Bar> {
    let mut bars = Vec::with_capacity(n);
    let mut price = 100.0_f64;
    let mut state = 0xDEAD_BEEF_1234_5678_u64;
    let mut next_unit = || {
        state = state.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        ((state >> 32) as u32 as f64) / (u32::MAX as f64) - 0.5
    };

    for i in 0..n {
        let t = i as f64;
        let regime_drift = 0.35 * (t / 11.0).sin() + 0.02;
        let open = price;
        let close = (open + regime_drift + next_unit() * 2.8).max(10.0);
        let wick = 0.35 + next_unit().abs() * 0.6;
        let high = open.max(close) + wick;
        let low = (open.min(close) - wick).max(1.0);
        bars.push(Bar {
            ts: 1_700_000_000 + (i as i64) * 86_400,
            open,
            high,
            low,
            close,
            volume: 10_000.0 + (t * 0.7).sin().abs() * 5_000.0,
            spread_bps: 2.0,
        });
        price = close;
    }
    bars
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let bars = synthetic_bars(360);
    let config = BacktestConfig {
        initial_equity: 10_000.0,
        qty: 50.0,
        slippage_bps: 1.5,
        maker_fee_bps: 1.0,
        taker_fee_bps: 4.0,
        order_type: OrderType::Taker,
        periods_per_year: 252.0,
    };

    let mut strat = SmaCrossover::new(5, 20);
    let result = Backtester::new(config)?.run(&bars, &mut strat)?;
    let m = result.metrics;

    let gross_total: f64 = result.trades.iter().map(|t| t.gross_pnl).sum();
    let net_total: f64 = result.trades.iter().map(|t| t.net_pnl).sum();
    let residual = (gross_total - m.total_fee_drag - m.total_slippage_drag - net_total).abs();

    println!("alpha-backtest-rs demo (360 synthetic daily bars, SMA 5/20)");
    println!("Closed trades : {}", m.total_trades);
    println!("Gross PnL     : {:+.4}", gross_total);
    println!("Fee drag      : -{:.4}", m.total_fee_drag);
    println!("Slippage drag : -{:.4}", m.total_slippage_drag);
    println!("Net PnL       : {:+.4} (attribution residual: {:.2e})", net_total, residual);
    println!("Total return  : {:+.2}%", m.total_return * 100.0);
    println!("Sharpe        : {:.3}", m.sharpe);
    println!("Sortino       : {:.3}", m.sortino);
    println!("Profit factor : {:.3}", m.profit_factor);
    println!("Max drawdown  : {:.2}%", m.max_drawdown * 100.0);
    println!("Win rate      : {:.2}%", m.win_rate * 100.0);

    let splits = walk_forward_splits(bars.len(), 120, 60, 60)?;
    println!("\nWalk-forward windows (train=120, test=60, step=60): {}", splits.len());
    for (i, (train, test)) in splits.iter().enumerate() {
        println!(
            "  WF-{}: train [{}..{}) | test [{}..{}) (gap={})",
            i + 1,
            train.start,
            train.end,
            test.start,
            test.end,
            test.start - train.end
        );
    }

    let trade_pnls: Vec<f64> = result.trades.iter().map(|t| t.net_pnl).collect();
    let (p50, p95, p99) = monte_carlo_drawdown(&trade_pnls, config.initial_equity, 1_000, 2027)?;
    println!(
        "\nMonte Carlo drawdown (1,000 trials, seed=2027): p50={:.2}%, p95={:.2}%, p99={:.2}%",
        p50 * 100.0,
        p95 * 100.0,
        p99 * 100.0
    );

    Ok(())
}

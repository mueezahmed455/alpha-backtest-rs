# alpha-backtest-rs

[![CI](https://github.com/mueezahmed455/alpha-backtest-rs/actions/workflows/ci.yml/badge.svg)](https://github.com/mueezahmed455/alpha-backtest-rs/actions/workflows/ci.yml)

Causal, event-driven backtesting harness in pure Rust (`std` only, edition 2024, zero external crates).

## What's included

- **Bar & strict CSV loader** (`Bar`, `parse_csv`, `load_csv`): rejects negative/zero prices, `high < low`, OHLC envelope violations, non-finite values, non-monotonic timestamps, and malformed rows.
- **Causal replay engine** (`Backtester`, `Strategy`): strategies observe one bar at a time at bar `t` close and emit target positions in `{-1, 0, 1}`. Fills execute strictly at bar `t + 1` open with half-spread, slippage bps, and maker/taker fee bps. Verifies `gross_pnl - fee_drag - slippage_drag == net_pnl` within `1e-9` on every closed trade.
- **Diagnostics** (`Metrics`): total return, annualized Sharpe & Sortino, profit factor, max drawdown, win rate, total fee drag, total slippage drag.
- **Walk-forward splitter** (`walk_forward_splits`): rolling `(train_range, test_range)` splits strictly preserving `train.end <= test.start`.
- **Monte Carlo trade-order permutation** (`monte_carlo_drawdown`): deterministic seeded Fisher-Yates shuffle returning `(p50, p95, p99)` drawdown percentiles.

## Usage

```bash
cargo test
cargo run
```

## Scope & limitations

- Research and validation harness only; no profit guarantees.
- Only a strict CSV loader is included here. Parquet/Arrow loaders and Python notebook bindings are future adapters.
- Single-instrument, fixed-quantity fills at next-bar open with linear bps slippage/fees; no order-book simulation, partial fills, or borrow/funding costs.

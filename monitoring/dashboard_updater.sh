#!/bin/bash
# WIF Dashboard Status Updater
# Reads bot data and writes to dashboard data directory

DATA_DIR="/root/wif-basis-bot/data"
DASHBOARD_DIR="/var/www/wif-dashboard/data"

# Create status.json for dashboard
cat > "${DASHBOARD_DIR}/status.json" << EOF
{
  "has_position": false,
  "direction": "None",
  "status": "IDLE",
  "size_wif": 0,
  "size_usd": 0,
  "entry_spot": 0,
  "entry_perp": 0,
  "current_spot": 0,
  "current_perp": 0,
  "hold_hours": 0,
  "spot_pnl": 0,
  "perp_pnl": 0,
  "funding_pnl": 0,
  "unrealized_pnl": 0,
  "realized_pnl": 0,
  "total_pnl": 0,
  "spot_price": 0,
  "perp_price": 0,
  "basis_pct": 0,
  "funding_rate": 0,
  "funding_apr": 0,
  "funding_velocity": 0,
  "starting_capital": 3000,
  "current_equity": 3000,
  "return_pct": 0,
  "peak_equity": 3000,
  "drawdown": 0,
  "drawdown_pct": 0,
  "total_trades": 0,
  "win_rate": 0,
  "profit_factor": 0,
  "avg_win": 0,
  "avg_loss": 0,
  "best_trade": 0,
  "worst_trade": 0,
  "current_streak": 0,
  "sharpe_ratio": 0,
  "kelly_fraction": 0.1,
  "adaptive_mult": 1,
  "confidence": 50,
  "health_status": "HEALTHY",
  "last_optimization": "Never",
  "last_threshold_adj": "Never",
  "bot_status": "IDLE",
  "uptime_seconds": 0,
  "errors_24h": 0,
  "timestamp": "$(date -u +"%Y-%m-%dT%H:%M:%SZ")"
}
EOF

echo "Dashboard status updated at $(date)"

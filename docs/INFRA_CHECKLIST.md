# SOL Basis Bot - Infrastructure Checklist

## ✅ COMPLETE

| Item | Choice | Cost | Status |
|------|--------|------|--------|
| VPS | Hetzner CPX21 (Ashburn) | $10.59/mo | ✅ |
| RPC | Helius Developer | $49/mo | ✅ |
| Email Alerts | SendGrid | Free | ✅ |
| Reporting | Google Sheets | Free | ✅ |
| Claude Code | Free tier | Free | ✅ |

---

## 🔐 ENVIRONMENT VARIABLES

Set these on your Hetzner server:

```bash
# Solana
export SOLANA_KEYPAIR_PATH="/home/user/wallet.json"
export SOLANA_RPC_URL="https://mainnet.helius-rpc.com/?api-key=YOUR_HELIUS_KEY"
export SOLANA_WS_URL="wss://mainnet.helius-rpc.com/?api-key=YOUR_HELIUS_KEY"

# Email Alerts (SendGrid)
export SENDGRID_API_KEY="SG.your-api-key-here"
export ALERT_EMAIL="brian@arrowcapital.com"

# Google Sheets Reporting
export GOOGLE_SHEETS_WEBHOOK="https://script.google.com/macros/s/AKfycbyIplthvYhOQQixq9eOSXa4ovteiG-AgDPpLfWzSJnN31oflBRIhYlfTyo-W11nrnNtgA/exec"

# Logging
export RUST_LOG="sol_basis_bot=info"
```

---

## 📧 EMAIL ALERTS

You'll receive:

1. **Daily Summary** (once per day)
   - Today's trades and P&L
   - Win rate, profit factor
   - Current position status
   - Funding/basis rates

2. **Critical Alerts** (immediate)
   - Bot crashed
   - Max drawdown hit
   - Critical funding reversal
   - RPC disconnected

---

## 📊 GOOGLE SHEETS

Data logged automatically:
- Trades (every open/close)
- Performance (periodic snapshots)
- Events (start/stop/errors)
- Positions (updates)
- Funding (rate snapshots)
- Alerts (warnings)

---

## 💰 MONTHLY COSTS

| Item | Cost |
|------|------|
| Hetzner CPX21 | $10.59 |
| Helius Developer | $49.00 |
| SendGrid | $0 |
| Google Sheets | $0 |
| **Total** | **$59.59/mo** |

Plus: Trading capital ($500 - $10,000)

---

## 🚀 DEPLOYMENT STEPS

1. SSH into Hetzner server
2. Clone repo: `git clone https://github.com/bmwtx3/sol-basis-bot.git`
3. Install Rust: `curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh`
4. Build: `cd sol-basis-bot && cargo build --release`
5. Set environment variables (add to `~/.bashrc`)
6. Run paper trading: `./target/release/sol-basis-bot --paper`
7. Monitor emails + Google Sheets for 1-2 weeks
8. Go live: `./target/release/sol-basis-bot`

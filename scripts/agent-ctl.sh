#!/usr/bin/env bash
# agent-ctl.sh — Manage AI agent services on this Mac mini.
# Usage: agent-ctl.sh <command> [target]
#   Commands: status, reset, restart
#   Targets:  nanoclaw, tinyclaw, opencrabs, all (default: all)

set -euo pipefail

NANOCLAW_DIR="$HOME/nanoclaw"
NANOCLAW_DB="$NANOCLAW_DIR/store/messages.db"
NANOCLAW_LABEL="com.nanoclaw"
NANOCLAW_PLIST="$HOME/Library/LaunchAgents/$NANOCLAW_LABEL.plist"

TINYCLAW_DIR="$HOME/.tinyclaw"
TINYCLAW_QUEUE="$TINYCLAW_DIR/queue/incoming"

OPENCRABS_DIR="$HOME/.opencrabs"
OPENCRABS_DB="$OPENCRABS_DIR/opencrabs.db"
OPENCRABS_MEMORY_DB="$OPENCRABS_DIR/memory/memory.db"
OPENCRABS_LABEL="com.opencrabs.agent"
OPENCRABS_PLIST="$HOME/Library/LaunchAgents/$OPENCRABS_LABEL.plist"

# --- helpers ----------------------------------------------------------------

bold()  { printf '\033[1m%s\033[0m' "$*"; }
green() { printf '\033[32m%s\033[0m' "$*"; }
red()   { printf '\033[31m%s\033[0m' "$*"; }
yellow(){ printf '\033[33m%s\033[0m' "$*"; }

is_launchd_running() {
    launchctl list 2>/dev/null | grep -q "$1"
}

is_process_running() {
    pgrep -f "$1" >/dev/null 2>&1
}

# --- status -----------------------------------------------------------------

status_nanoclaw() {
    printf "  %-12s " "NanoClaw:"
    if is_launchd_running "$NANOCLAW_LABEL"; then
        green "running"; echo " (launchd: $NANOCLAW_LABEL)"
    else
        red "stopped"; echo ""
    fi
}

status_tinyclaw() {
    printf "  %-12s " "TinyClaw:"
    if is_process_running "queue-processor.js"; then
        green "running"; echo " (node queue-processor.js)"
    else
        red "stopped"; echo ""
    fi
}

status_opencrabs() {
    printf "  %-12s " "OpenCrabs:"
    if is_launchd_running "$OPENCRABS_LABEL"; then
        green "running"; echo " (launchd: $OPENCRABS_LABEL)"
    else
        red "stopped"; echo ""
    fi
}

cmd_status() {
    echo "Agent service status:"
    status_nanoclaw
    status_tinyclaw
    status_opencrabs
}

# --- restart ----------------------------------------------------------------

restart_nanoclaw() {
    echo "Restarting NanoClaw..."
    if is_launchd_running "$NANOCLAW_LABEL"; then
        launchctl unload "$NANOCLAW_PLIST" 2>/dev/null || true
        sleep 1
    fi
    launchctl load "$NANOCLAW_PLIST"
    echo "  $(green 'done')"
}

restart_tinyclaw() {
    echo "Restarting TinyClaw..."
    # Kill existing queue-processor processes
    pkill -f "queue-processor.js" 2>/dev/null || true
    sleep 1
    # Start in background
    cd "$TINYCLAW_DIR" && nohup node dist/queue-processor.js >> "$TINYCLAW_DIR/logs/queue.log" 2>&1 &
    echo "  $(green 'done') (PID: $!)"
}

restart_opencrabs() {
    echo "Restarting OpenCrabs..."
    if is_launchd_running "$OPENCRABS_LABEL"; then
        launchctl unload "$OPENCRABS_PLIST" 2>/dev/null || true
        sleep 1
    fi
    launchctl load "$OPENCRABS_PLIST"
    echo "  $(green 'done')"
}

cmd_restart() {
    local target="${1:-all}"
    case "$target" in
        nanoclaw)  restart_nanoclaw ;;
        tinyclaw)  restart_tinyclaw ;;
        opencrabs) restart_opencrabs ;;
        all)
            restart_nanoclaw
            restart_tinyclaw
            restart_opencrabs
            ;;
        *) echo "Unknown target: $target"; exit 1 ;;
    esac
}

# --- reset ------------------------------------------------------------------

reset_nanoclaw() {
    echo "Resetting NanoClaw messages..."
    if is_launchd_running "$NANOCLAW_LABEL"; then
        launchctl unload "$NANOCLAW_PLIST" 2>/dev/null || true
        sleep 1
    fi
    if [ -f "$NANOCLAW_DB" ]; then
        sqlite3 "$NANOCLAW_DB" "DELETE FROM messages; VACUUM;"
        echo "  Cleared messages.db"
    else
        echo "  $(yellow 'messages.db not found, skipping')"
    fi
    launchctl load "$NANOCLAW_PLIST"
    echo "  $(green 'done')"
}

reset_tinyclaw() {
    echo "Resetting TinyClaw queue..."
    pkill -f "queue-processor.js" 2>/dev/null || true
    sleep 1
    local count
    count=$(find "$TINYCLAW_QUEUE" -name '*.json' 2>/dev/null | wc -l | tr -d ' ')
    rm -f "$TINYCLAW_QUEUE"/*.json 2>/dev/null || true
    echo "  Removed $count queued messages"
    cd "$TINYCLAW_DIR" && nohup node dist/queue-processor.js >> "$TINYCLAW_DIR/logs/queue.log" 2>&1 &
    echo "  $(green 'done') (PID: $!)"
}

reset_opencrabs() {
    echo "Resetting OpenCrabs messages..."
    if is_launchd_running "$OPENCRABS_LABEL"; then
        launchctl unload "$OPENCRABS_PLIST" 2>/dev/null || true
        sleep 1
    fi
    if [ -f "$OPENCRABS_DB" ]; then
        sqlite3 "$OPENCRABS_DB" "DELETE FROM messages; VACUUM;"
        echo "  Cleared opencrabs.db"
    fi
    if [ -f "$OPENCRABS_MEMORY_DB" ]; then
        sqlite3 "$OPENCRABS_MEMORY_DB" "DELETE FROM messages; VACUUM;"
        echo "  Cleared memory.db"
    fi
    launchctl load "$OPENCRABS_PLIST"
    echo "  $(green 'done')"
}

cmd_reset() {
    local target="${1:-all}"
    case "$target" in
        nanoclaw)  reset_nanoclaw ;;
        tinyclaw)  reset_tinyclaw ;;
        opencrabs) reset_opencrabs ;;
        all)
            reset_nanoclaw
            reset_tinyclaw
            reset_opencrabs
            ;;
        *) echo "Unknown target: $target"; exit 1 ;;
    esac
}

# --- main -------------------------------------------------------------------

cmd="${1:-}"
shift 2>/dev/null || true

case "$cmd" in
    status)  cmd_status ;;
    restart) cmd_restart "$@" ;;
    reset)   cmd_reset "$@" ;;
    *)
        echo "Usage: $(basename "$0") <command> [target]"
        echo ""
        echo "Commands:"
        echo "  status              Show running state of each service"
        echo "  restart [target]    Restart a service (default: all)"
        echo "  reset [target]      Clear messages/queue and restart (default: all)"
        echo ""
        echo "Targets: nanoclaw, tinyclaw, opencrabs, all"
        exit 1
        ;;
esac

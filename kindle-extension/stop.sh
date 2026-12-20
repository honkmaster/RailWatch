#!/bin/sh
pidfile=/tmp/railwatch.pid
if [ -f "$pidfile" ]; then
    pid=$(cat "$pidfile")
    case "$pid" in
        ''|*[!0-9]*) exit 1 ;;
    esac
    if [ -r "/proc/$pid/cmdline" ] && tr '\000' ' ' < "/proc/$pid/cmdline" | grep -q '/railwatch'; then
        kill "$pid" 2>/dev/null
    fi
    rm -f "$pidfile"
fi

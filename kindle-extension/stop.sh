#!/bin/sh
pidfile=/tmp/railwatch.pid
if [ -f "$pidfile" ]; then
    pid=$(cat "$pidfile")
    case "$pid" in
        ''|*[!0-9]*) exit 1 ;;
    esac
    if [ -r "/proc/$pid/cmdline" ] && tr '\000' ' ' < "/proc/$pid/cmdline" | grep -Eq '(^|[ /])(railwatch|supervisor\.sh)( |$)'; then
        kill "$pid" 2>/dev/null
        attempts=0
        while kill -0 "$pid" 2>/dev/null && [ "$attempts" -lt 5 ]; do
            sleep 1
            attempts=$((attempts + 1))
        done
        if kill -0 "$pid" 2>/dev/null; then
            echo "Railwatch did not stop; sleep setting left unchanged" >&2
            exit 1
        fi
    fi
    rm -f "$pidfile"
fi
cd /mnt/us/extensions/Railwatch || exit 1
result=0
./restore-sleep.sh || result=1
./restore-frontlight.sh || result=1
exit "$result"

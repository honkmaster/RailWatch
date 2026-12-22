#!/bin/sh
cd /mnt/us/extensions/Railwatch || exit 1
PATH=/usr/bin:/usr/sbin:/bin:/sbin:$PATH
export PATH

# A deployment-specific marker opts the older 600x800 Kindle 4 into
# framebuffer image scaling without affecting Paperwhite installations.
if [ -f /mnt/us/extensions/Railwatch/kindle4 ]; then
    RAILWATCH_KINDLE4=1
    export RAILWATCH_KINDLE4
fi

child=
prior=$(lipc-get-prop -i com.lab126.powerd preventScreenSaver 2>/dev/null)
case "$prior" in
    0|1)
        if printf '%s\n' "$prior" > /tmp/railwatch-sleep-before; then
            if ! lipc-set-prop -i com.lab126.powerd preventScreenSaver 1; then
                echo "Could not prevent the screensaver" >&2
                rm -f /tmp/railwatch-sleep-before
            fi
        fi
        ;;
    *)
        echo "Could not read the previous screensaver setting; leaving it unchanged" >&2
        ;;
esac

cleanup() {
    trap - EXIT INT TERM
    if [ -n "$child" ]; then
        kill "$child" 2>/dev/null
        wait "$child" 2>/dev/null
    fi
    ./restore-sleep.sh
    ./restore-frontlight.sh
    lipc-set-prop com.lab126.appmgrd start app://com.lab126.booklet.home >/dev/null 2>&1 || true
    if [ -f /tmp/railwatch.pid ] && [ "$(cat /tmp/railwatch.pid)" = "$$" ]; then
        rm -f /tmp/railwatch.pid
    fi
}
trap cleanup EXIT
trap 'exit 0' INT TERM

./railwatch /mnt/us/documents/railwatch.json &
child=$!
wait "$child"

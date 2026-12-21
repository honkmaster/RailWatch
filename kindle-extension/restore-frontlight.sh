#!/bin/sh
state=/tmp/railwatch-frontlight-before
brightness=/sys/class/backlight/max77696-bl/brightness
maximum=/sys/class/backlight/max77696-bl/max_brightness
if [ -f "$state" ]; then
    prior=$(cat "$state") || exit 1
    max=$(cat "$maximum") || exit 1
    case "$prior:$max" in
        *[!0-9:]*|:*|*:) echo "Invalid saved frontlight value" >&2; exit 1 ;;
    esac
    if [ "$prior" -le "$max" ] && printf '%s' "$prior" > "$brightness"; then
        rm -f "$state"
    else
        echo "Could not restore the frontlight; saved value retained" >&2
        exit 1
    fi
fi

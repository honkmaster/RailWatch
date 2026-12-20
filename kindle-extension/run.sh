#!/bin/sh
cd /mnt/us/extensions/Railwatch || exit 1
./stop.sh || exit 1
./supervisor.sh >/mnt/us/extensions/Railwatch/railwatch.log 2>&1 &
echo "$!" > /tmp/railwatch.pid

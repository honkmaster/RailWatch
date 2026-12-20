#!/bin/sh
cd /mnt/us/extensions/Railwatch || exit 1
./stop.sh
./railwatch /mnt/us/documents/railwatch.json >/mnt/us/extensions/Railwatch/railwatch.log 2>&1 &
echo "$!" > /tmp/railwatch.pid

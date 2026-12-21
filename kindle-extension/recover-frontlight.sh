#!/bin/sh
cd /mnt/us/extensions/Railwatch || exit 1
./stop.sh || exit 1
./restore-frontlight.sh

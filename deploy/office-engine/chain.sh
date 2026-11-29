#!/bin/bash
# waits for Qt, then builds LibreOffice
while ! grep -q '^exit ' /w/01-qt.log; do sleep 60; done
if grep -q '^qt-done' /w/01-qt.log; then bash /w/scripts/02-lo.sh > /w/02-lo.log 2>&1; echo "exit $?" >> /w/02-lo.log; fi

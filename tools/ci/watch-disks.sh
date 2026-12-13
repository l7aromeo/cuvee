#!/usr/bin/env bash
# Records every mount, unmount, file removal, rename and signal on a CI
# runner, so a job whose disk images or files vanish under it leaves a record
# of what detached or removed them: GitHub wipes the runner and its system
# log when the job ends. It is here for #251 and comes out once #251 is
# fixed.
#
#   watch-disks.sh start <folder>  records into <folder> until stopped
#   watch-disks.sh stop <folder>   stops, adding the mounts and images then
#
# Endpoint Security names the process behind each event. Exec events, which
# would carry arguments and environment, are not recorded. Nor are exit
# events: a job ends tens of thousands of processes, more than eslogger
# keeps up with, and a removal or rename names the process behind it.
set -euo pipefail

usage="usage: watch-disks.sh start|stop <folder>"
action="${1:?$usage}"
folder="${2:?$usage}"
mkdir -p "$folder"

case "$action" in
    start)
        # Left running for the job's later steps; the runner ends it with
        # the job.
        nohup sudo eslogger mount unmount unlink rename signal \
            > "$folder/events.jsonl" 2> "$folder/eslogger.err" &
        ;;
    stop)
        # SIGINT lets eslogger finish its last record. None running, as
        # when the job failed before `start`, is not an error.
        sudo pkill -INT -x eslogger || true
        mount > "$folder/mounts.txt"
        hdiutil info -plist > "$folder/hdiutil-info.plist" 2>&1 || true
        # eslogger ran as root; the upload reads as the runner's user.
        sudo chown -R "$(id -u)" "$folder"
        ;;
    *)
        echo "$usage" >&2
        exit 2
        ;;
esac

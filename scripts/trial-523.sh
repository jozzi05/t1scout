#!/usr/bin/env bash
# Trial #523 (never merged): run the ignored jobs_trial tests. Usage: trial-523.sh states|latency <out-dir on a real disk>
# `states` runs the tests that count or observe (side by side); `latency` runs the timed ones alone, one after another.
set -euo pipefail
mode=$1 out=$2
mkdir -p "$out/tmp"
export TMPDIR="$out/tmp"
bin=$(cargo test --release --locked -p t1scout --lib --no-run --message-format=json 2>/dev/null |
  grep -o '"executable":"[^"]*"' | tail -1 | cut -d'"' -f4)
run() { # name, log
  { echo "# $1 $(git rev-parse --short HEAD) $(date -u +%FT%TZ) load $(cut -d' ' -f1-3 /proc/loadavg) $(df --output=fstype "$TMPDIR" | tail -1)"
    "$bin" "jobs_trial::$1" --ignored --exact --test-threads=1 --nocapture
    echo "# end $(date -u +%FT%TZ) load $(cut -d' ' -f1-3 /proc/loadavg)"; } > "$out/$2.log" 2>&1
}
cd crates/t1scout
case $mode in
  states)
    for t in q1_killed_during_job q1b_killed_after_finish_before_ack q1c_job_that_always_kills_the_server q2_off_at_scheduled_time q3_longer_than_interval \
      q4_retries_used_up q4b_panicking_job \
      q4c_worker_ended_by_a_database_error q7_migrations q8_shutdown q9_dst q9_past_tick; do run "$t" "$t" & done
    for i in 0 1 2; do T1SCOUT_TRIAL_IDLE=$i run q11_idle_cost "q11_idle_cost_$i" & done
    wait ;;
  latency)
    for t in q5_upload_cost q5g_large_uploads q5b_pickup_latency q6_enqueue_in_write_tx q11_fetch_with_many_finished_rows; do
      run "$t" "$t"
    done ;;
esac

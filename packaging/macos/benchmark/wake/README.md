# Isolated lower-cap experiment

The distribution and the paired stock/Motion workflow are not changed by this
experiment. Run it on a clean GitHub-hosted Apple Silicon guest, never an
installed client. One job obtains the exact Motion input revision
`6eea16426cd24fa0623a235757bee2d721edbaff` twice via checked archives of
the same checkout. It rejects a different tree, source hash, lockfile, target,
toolchain or unexpected baseline. The second archive changes only the pacer:
`candidate/pacing.patch` plus `candidate/pacing/one_shot.rs`. Nothing is
applied to the source checkout. The lab's own revision and both pre-probe
source and binary hashes are in `build.json`. The `revision` field of each
trial is the **input** revision, not an assertion that the instrumented
demo or proposed timer belongs to a distributed build.

Both binaries compile the same offline demo workload and probes. No access
tokens, stored profiles or external images. Only the child demo receives the
temporary fixture path. The unmodified benchmark follows the system power
state. A separate Saver case sets the in-process power condition for
`sync_power` only and requires the actual app budget to be Saver. It does not
change the OS power mode or pretend to measure battery consumption. A
separate private pacer performs 12 synthetic transition assertions at startup
(focus loss, hidden, refocus, power and cap changes). It does not take focus
away from the application. The normal stationary phase measures idle
callbacks and the first input after a quiet interval.

The run order has 18 trials across both variants. Display-paced and 30-cap
trials plus Saver each have one AB and one BA pair. The 60 and 120 settings
are controls on this **60 Hz VM**, not a 120 Hz demonstration. One extra
30-cap pair omits the external display clock. There is **no** Metal submission
or presentation observer in either binary. Callback gaps are not estimates
of displayed frame drops. Raw wait times span the pacer's scheduling call
and its wait; only positive requests enter the lateness distribution.
`queue_ready` means the proposed timer had a live queue after the wait; the
fallback drops that queue. No timer status is inferred from callback rate.

The predeclared check requires repeated original slowdowns with and without
the clock, including overlong waits and adjacent >65 ms then <8 ms callback
gaps. It requires the proposed path to recover 28.5–31.5 scroll callbacks/s
at 30 and in Saver, with p95 ≤50 ms, p99 ≤67 ms and at most one such burst
per scroll. It also checks both panel phases, no extra waits at or above
native rate, idle/first wake, matching input and power state, CPU, renderer,
viewport, and control cadence. See `analysis.py` for thresholds. Incomplete
or conflicting measurements fail closed and retain the available evidence.
Replay from this directory with `python3 -B analysis.py /path/to/results`.
Only numeric/metadata JSON and a Markdown summary are uploaded. The job
does not sign, publish or alter any release or release branch.

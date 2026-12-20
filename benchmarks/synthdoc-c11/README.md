# C11 model-free paired family-document benchmark

This test generates original fictional French documents at runtime. It reads no
private, DEV, VAL, TEST, model, ONNX Runtime or Qwen inputs. It does not modify
existing benchmark data, oracles or shipping builds.

Run the exact same test source on each revision:

    cargo test -p anonym-core --lib --features nemo-c11,nemo-replay,identity-diagnostics paired_synthdoc_familial_c11_benchmark -- --nocapture

The lines beginning with `C11_SYNTH` are JSON. Compare per variant and per
injection stage, not by pooling unlike inputs. Profiles A/B/C apply to primary
one-word observations; alternatives may add extra native hypotheses. UTF-8 byte
boundaries come from construction, not from inference or engine output.

- Native-before-projection uses the C11 native finalizer and real evidence
  mapping without model execution. A candidate introducing a new runtime evidence
  channel must explicitly pass that evidence in this harness before claiming it
  was benchmarked.
- Direct injection submits exact primary product observations, intentionally
  skipping native inference and projection. It is not a simulated model run.
- Review-plan coverage is a potential, not an export guarantee. The test only
  measures actual output and reopening/restoration after accepted review choices.
  A blocked case is not exported and is not recorded as zero leaks.
- Pair errors are measured from annotated owners. An unobserved pair is not an
  incorrect pair. Abstention errors are pre-review automatic attribution on
  witness ranges known to require a human. The direct keep decision is an
  oracle diagnostic rather than a UI action count.
- Rust group eligibility is not measured React eligibility or actual clicks.
  Wall time measures the product portion and is informational, not CPU time
  or a memory benchmark.

## Replaying the historical ablation

On Linux with Python 3, Git, the pinned Rust toolchain, and Cargo dependencies
already cached, run:

    python3 benchmarks/synthdoc-c11/run-ablation.py --out /tmp/c11-ablation

Each cell is reconstructed from the exact published common base and a
digest-checked chain of incremental source-only Rust overlays. It builds in a
new temporary source tree and a new target directory; no shared executable,
detector, model or private file can enter the test. The runner compares all six
deterministic records per historical cell to `ablation-results.json`, excluding
only timings. CPU and maximum RSS describe a single isolated Linux benchmark
process; they are not Windows timings. Logs are retained; temporary source and
targets are removed after each run.

An additional `--cell R4` reproduces the isolated change to individual candidate
generation (`review_assignments.rs`) on R23, without the changes to
`nemo_exact_group_research.rs`. Compare it with R23 and historical R45 to
separate candidate effects from the group changes, including corroboration.
This is a supplemental experiment, not a rewrite of the published table.
The narrower `--cell R2approx` counterfactual starts from R23 and uses a
test-only overlay to disable the untitled `person_name` route in
`component_role`. Typed and titled name routes remain intact. Comparing it
with R23 isolates the effect of this route, not every effect of R3; general
documentary-role consolidation and mononym handling remain intertwined.

The current benchmark also scores identity attribution against unique,
independently annotated full-name keys. Incorrect linked owners, correct
links, unavailable owner keys, and no exact owner are separate categories.
The ground-truth denominator excludes unresolved and mandatory-abstention spans;
those retain their own privacy counters. Candidate quality counts exact known
pending rows with at least one compatible option of each kind; categories
can overlap. This measures fixture coverage, not the set of all valid candidate
owners for ambiguous names. No names, pseudonyms, or byte offsets are emitted.
These additional counters are not retroactively included in the old results.

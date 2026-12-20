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

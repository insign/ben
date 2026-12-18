# ben

A portable CPU benchmark for Linux and macOS.

ben runs eight fixed tests on one thread and then across all available logical
CPUs. The total is the sum of the single-thread and multi-thread scores. Scores
are displayed like byte sizes (MB, GB); higher is faster. The work is fixed so
scores can be compared across chips. As a reference, a single-thread score of
about 1.00 GB matches the Dart AOT baseline on an Intel Core i7-13650HX.

## Quick start

Download the [release binary](https://github.com/insign/ben/releases/latest)
for your OS and CPU. For example, on x86-64 Linux:

```sh
chmod +x ben-linux-x86_64
./ben-linux-x86_64
```

To build from source:

```sh
cargo build --release
./target/release/ben
```

Compare chips only with the portable release binaries, on an idle machine.
Builds made with `-C target-cpu=native` print `build=native` and are not comparable.

Exit codes: `0` valid, `1` invalid, `2` error.

## Example scores

Mean scores from portable Rust runs on the performance profile:

```text
Single-thread score :  1.35 GB
Multi-thread score  : 13.75 GB
Total score         : 15.10 GB
```

The old shell/Dart toolkit is on the [`arquivo` branch](https://github.com/insign/ben/tree/arquivo).

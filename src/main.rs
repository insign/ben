#![forbid(unsafe_code)]

#[cfg(not(any(unix, windows)))]
compile_error!("ben supports Unix and Windows only");

#[cfg(unix)]
use std::fs;
#[cfg(windows)]
use std::path::PathBuf;
use std::{
    env,
    hint::black_box,
    io::{self, Write},
    process::{Command, ExitCode},
    sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering::Relaxed},
    sync::{Barrier, OnceLock},
    thread,
    time::Instant,
};

const VERSION: &str = "1.0";
const TEST_COUNT: usize = 8;
const BLOCKS_SINGLE: usize = 32;
const BLOCKS_PER_WORKER: usize = 32;
const WARMUP_REPS: usize = 1;
const TIMED_REPS: usize = 5;
const TOTAL_REPS: usize = WARMUP_REPS + TIMED_REPS;
const NOISY_SPREAD: f64 = 0.10;

struct Test {
    name: &'static str,
    repeats: u64,
    expected: u64,
    reference: f64,
    kernel: fn(&mut Workspace, u64, &mut usize) -> u64,
}

const TESTS: [Test; TEST_COUNT] = [
    Test {
        name: "int-hash",
        repeats: 16,
        expected: 0xd23ffc7f4f1cad91,
        reference: 80.2,
        kernel: Workspace::int_hash,
    },
    Test {
        name: "sha256",
        repeats: 120,
        expected: 0x3fe3aa17e80dc74b,
        reference: 79.6,
        kernel: Workspace::hash,
    },
    Test {
        name: "sieve",
        repeats: 2,
        expected: 0xaf7ff5bee0f2c625,
        reference: 75.0,
        kernel: Workspace::sieve,
    },
    Test {
        name: "nqueens",
        repeats: 3,
        expected: 0x127fb1d01f624e8f,
        reference: 70.9,
        kernel: Workspace::queens,
    },
    Test {
        name: "quicksort",
        repeats: 4,
        expected: 0x9c8e6dbbafe3b485,
        reference: 85.7,
        kernel: Workspace::sort,
    },
    Test {
        name: "matmul",
        repeats: 2,
        expected: 0xb905f45d2b7e1ca5,
        reference: 91.8,
        kernel: Workspace::multiply,
    },
    Test {
        name: "mandelbrot",
        repeats: 1,
        expected: 0x311b786ffb7b1a62,
        reference: 99.1,
        kernel: Workspace::mandelbrot,
    },
    Test {
        name: "pointer-chase",
        repeats: 2,
        expected: 0x0bd25bf096594e01,
        reference: 109.0,
        kernel: Workspace::chase,
    },
];

const GOLD: u64 = 0x9e3779b97f4a7c15;
const MIX1: u64 = 0xbf58476d1ce4e5b9;
const MIX2: u64 = 0x94d049bb133111eb;
const FNV0: u64 = 0xcbf29ce484222325;
const FNVP: u64 = 0x100000001b3;
const SHA_BYTES: usize = 16_384;
const SIEVE_LIMIT: usize = 2_097_152;
const SORT_LENGTH: usize = 65_536;
const MATRIX_SIZE: usize = 192;
const CHASE_LENGTH: u32 = 1 << 22;

struct SplitMix64(u64);

impl SplitMix64 {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(GOLD);
        let z = (self.0 ^ (self.0 >> 30)).wrapping_mul(MIX1);
        let z = (z ^ (z >> 27)).wrapping_mul(MIX2);
        z ^ (z >> 31)
    }

    fn key(&mut self) -> i64 {
        (self.next() >> 1) as i64
    }

    fn matrix_cell(&mut self) -> f64 {
        (self.next() >> 60) as f64 - 8.0
    }
}

fn combine(a: u64, v: u64) -> u64 {
    (a ^ v).wrapping_mul(FNVP)
}

struct Workspace {
    sha_buffer: Vec<u8>,
    sha: Sha256,
    flags: Vec<u8>,
    sort_source: Vec<i64>,
    sort_work: Vec<i64>,
    mat_a: Vec<f64>,
    mat_b: Vec<f64>,
    mat_c: Vec<f64>,
    next: Vec<u32>,
}

impl Workspace {
    fn new() -> Self {
        let mut sha_buffer = vec![0; SHA_BYTES];
        let mut generator = SplitMix64(1002);
        for word in sha_buffer.as_chunks_mut::<8>().0 {
            *word = generator.next().to_le_bytes();
        }
        let mut generator = SplitMix64(1005);
        let sort_source = (0..SORT_LENGTH).map(|_| generator.key()).collect();
        let mut generator = SplitMix64(1006);
        let cells = MATRIX_SIZE * MATRIX_SIZE;
        let mat_a = (0..cells).map(|_| generator.matrix_cell()).collect();
        let mat_b = (0..cells).map(|_| generator.matrix_cell()).collect();
        Self {
            sha_buffer,
            sha: Sha256::new(),
            flags: vec![0; SIEVE_LIMIT + 1],
            sort_source,
            sort_work: vec![0; SORT_LENGTH],
            mat_a,
            mat_b,
            mat_c: vec![0.0; cells],
            next: sattolo(CHASE_LENGTH, 1008),
        }
    }

    fn run_block(&mut self, test: &Test) -> u64 {
        let mut index = 0;
        let mut checksum = FNV0;
        for rep in 0..test.repeats {
            checksum = combine(checksum, (test.kernel)(self, rep, &mut index));
        }
        black_box(checksum)
    }

    fn int_hash(&mut self, rep: u64, _: &mut usize) -> u64 {
        let mut generator = SplitMix64(1001 + black_box(rep));
        let mut sum = 0_u64;
        for _ in 0..1 << 20 {
            sum = sum.wrapping_add(generator.next());
        }
        sum
    }

    fn hash(&mut self, rep: u64, _: &mut usize) -> u64 {
        let buffer = black_box(self.sha_buffer.as_mut_slice());
        buffer[..8].copy_from_slice(&rep.to_le_bytes());
        let digest = self.sha.digest(buffer);
        (u64::from(digest[0]) << 32) | u64::from(digest[1])
    }

    fn sieve(&mut self, _: u64, _: &mut usize) -> u64 {
        let flags = black_box(self.flags.as_mut_slice());
        sieve_mark(flags);
        let (mut count, mut sum) = (0_u64, 0_u64);
        for (i, &flag) in flags.iter().enumerate().skip(2) {
            if flag == 0 {
                count = count.wrapping_add(1);
                sum = sum.wrapping_add(i as u64);
            }
        }
        combine(combine(FNV0, count), sum)
    }

    fn queens(&mut self, _: u64, _: &mut usize) -> u64 {
        queens_solve(0, 0, 0, black_box((1 << 12) - 1))
    }

    fn sort(&mut self, _: u64, _: &mut usize) -> u64 {
        let work = black_box(self.sort_work.as_mut_slice());
        work.copy_from_slice(black_box(self.sort_source.as_slice()));
        quicksort(work);
        weighted_sum(work.iter().copied())
    }

    fn multiply(&mut self, _: u64, _: &mut usize) -> u64 {
        let c = black_box(self.mat_c.as_mut_slice());
        matmul(
            black_box(self.mat_a.as_slice()),
            black_box(self.mat_b.as_slice()),
            c,
            MATRIX_SIZE,
        );
        weighted_sum(c.iter().map(|&value| value as i64))
    }

    fn mandelbrot(&mut self, _: u64, _: &mut usize) -> u64 {
        let (min_x, min_y, step) = black_box((-2.0, -1.25, 2.5 / 256.0));
        let mut checksum = FNV0;
        for y in 0..256 {
            let cy = min_y + f64::from(y) * step;
            for x in 0..256 {
                let cx = min_x + f64::from(x) * step;
                checksum = combine(checksum, mandel_point(cx, cy));
            }
        }
        checksum
    }

    fn chase(&mut self, _: u64, index: &mut usize) -> u64 {
        let next = black_box(self.next.as_slice());
        let mut current = *index;
        let mut sum = 0_u64;
        for _ in 0..1 << 18 {
            current = next[current] as usize;
            sum = sum.wrapping_add(current as u64);
        }
        *index = current;
        sum
    }
}

const SHA_INIT: [u32; 8] = [
    0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19,
];

const SHA_K: [u32; 64] = [
    0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
    0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
    0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
    0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
    0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
    0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
    0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
    0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
];

struct Sha256 {
    schedule: [u32; 64],
    tail: [u8; 128],
}

impl Sha256 {
    fn new() -> Self {
        Self {
            schedule: [0; 64],
            tail: [0; 128],
        }
    }

    fn digest(&mut self, data: &[u8]) -> [u32; 8] {
        let mut state = SHA_INIT;
        let (blocks, rest) = data.as_chunks::<64>();
        for block in blocks {
            Self::compress(&mut state, &mut self.schedule, block);
        }
        self.tail.fill(0);
        self.tail[..rest.len()].copy_from_slice(rest);
        self.tail[rest.len()] = 0x80;
        let tail_len = if rest.len() < 56 { 64 } else { 128 };
        let bits = (data.len() as u64).wrapping_mul(8);
        self.tail[tail_len - 8..tail_len].copy_from_slice(&bits.to_be_bytes());
        for block in self.tail[..tail_len].as_chunks::<64>().0 {
            Self::compress(&mut state, &mut self.schedule, block);
        }
        state
    }

    fn compress(state: &mut [u32; 8], w: &mut [u32; 64], block: &[u8; 64]) {
        for (word, &bytes) in w.iter_mut().zip(block.as_chunks::<4>().0) {
            *word = u32::from_be_bytes(bytes);
        }
        for t in 16..64 {
            let x = w[t - 15];
            let y = w[t - 2];
            let s0 = x.rotate_right(7) ^ x.rotate_right(18) ^ (x >> 3);
            let s1 = y.rotate_right(17) ^ y.rotate_right(19) ^ (y >> 10);
            w[t] = w[t - 16]
                .wrapping_add(s0)
                .wrapping_add(w[t - 7])
                .wrapping_add(s1);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut h] = *state;
        for (&word, k) in w.iter().zip(SHA_K) {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ (!e & g);
            let t1 = h
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(k)
                .wrapping_add(word);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let t2 = s0.wrapping_add(maj);
            h = g;
            g = f;
            f = e;
            e = d.wrapping_add(t1);
            d = c;
            c = b;
            b = a;
            a = t1.wrapping_add(t2);
        }
        for (word, value) in state.iter_mut().zip([a, b, c, d, e, f, g, h]) {
            *word = word.wrapping_add(value);
        }
    }
}

fn sieve_mark(flags: &mut [u8]) {
    flags.fill(0);
    flags[..2].fill(1);
    let mut p = 2;
    while p * p < flags.len() {
        if flags[p] == 0 {
            for flag in flags[p * p..].iter_mut().step_by(p) {
                *flag = 1;
            }
        }
        p += 1;
    }
}

fn queens_solve(cols: u32, left: u32, right: u32, all: u32) -> u64 {
    if cols == all {
        return 1;
    }
    let mut available = !(cols | left | right) & all;
    let mut count = 0_u64;
    while available != 0 {
        #[allow(
            clippy::manual_isolate_lowest_one,
            reason = "use the specified wrapping bit operation"
        )]
        let bit = available & available.wrapping_neg();
        available ^= bit;
        count = count.wrapping_add(queens_solve(
            cols | bit,
            (left | bit) << 1,
            (right | bit) >> 1,
            all,
        ));
    }
    count
}

fn quicksort(mut a: &mut [i64]) {
    while a.len() > 16 {
        let hi = a.len() - 1;
        let mid = hi / 2;
        if a[mid] < a[0] {
            a.swap(mid, 0);
        }
        if a[hi] < a[0] {
            a.swap(hi, 0);
        }
        if a[hi] < a[mid] {
            a.swap(hi, mid);
        }
        let pivot = a[mid];
        let mut i = 0;
        let mut j = a.len();
        loop {
            while a[i] < pivot {
                i += 1;
            }
            j -= 1;
            while a[j] > pivot {
                j -= 1;
            }
            if i >= j {
                break;
            }
            a.swap(i, j);
            i += 1;
        }
        let (left, right) = a.split_at_mut(j + 1);
        if left.len() <= right.len() {
            quicksort(left);
            a = right;
        } else {
            quicksort(right);
            a = left;
        }
    }
    for i in 1..a.len() {
        let value = a[i];
        let mut j = i;
        while j > 0 && a[j - 1] > value {
            a[j] = a[j - 1];
            j -= 1;
        }
        a[j] = value;
    }
}

fn weighted_sum(values: impl Iterator<Item = i64>) -> u64 {
    values.enumerate().fold(0_u64, |sum, (i, value)| {
        sum.wrapping_add((i as u64 + 1).wrapping_mul(value as u64))
    })
}

fn matmul(a: &[f64], b: &[f64], c: &mut [f64], n: usize) {
    c.fill(0.0);
    for (a_row, c_row) in a.chunks_exact(n).zip(c.chunks_exact_mut(n)) {
        for (&aik, b_row) in a_row.iter().zip(b.chunks_exact(n)) {
            for (cij, &bkj) in c_row.iter_mut().zip(b_row) {
                *cij += aik * bkj;
            }
        }
    }
}

fn mandel_point(cx: f64, cy: f64) -> u64 {
    let (mut zr, mut zi) = (0.0, 0.0);
    let mut iterations = 0;
    while iterations < 256 {
        let zr2 = zr * zr;
        let zi2 = zi * zi;
        if zr2 + zi2 > 4.0 {
            break;
        }
        zi = (2.0 * zr) * zi + cy;
        zr = (zr2 - zi2) + cx;
        iterations += 1;
    }
    iterations
}

fn sattolo(length: u32, seed: u64) -> Vec<u32> {
    let mut next: Vec<_> = (0..length).collect();
    let mut generator = SplitMix64(seed);
    for i in (1..next.len()).rev() {
        let j = ((generator.next() >> 33) as usize) % i;
        next.swap(i, j);
    }
    next
}

fn self_tests() -> Vec<&'static str> {
    let mut failures = Vec::new();
    let mut generator = SplitMix64(0);
    if [generator.next(), generator.next()] != [0xe220a8397b1dcdaf, 0x6e789e6aa1b965f4] {
        failures.push("splitmix64");
    }

    let mut sha = Sha256::new();
    let empty = [
        0xe3b0c442, 0x98fc1c14, 0x9afbf4c8, 0x996fb924, 0x27ae41e4, 0x649b934c, 0xa495991b,
        0x7852b855,
    ];
    let abc = [
        0xba7816bf, 0x8f01cfea, 0x414140de, 0x5dae2223, 0xb00361a3, 0x96177a9c, 0xb410ff61,
        0xf20015ad,
    ];
    if sha.digest(b"") != empty || sha.digest(b"abc") != abc {
        failures.push("sha256");
    }

    let mut flags = vec![0; 1_000_001];
    sieve_mark(&mut flags);
    if flags.iter().filter(|&&flag| flag == 0).count() != 78_498 {
        failures.push("sieve");
    }

    if [(8, 92), (10, 724), (12, 14_200)]
        .into_iter()
        .any(|(n, count)| queens_solve(0, 0, 0, (1 << n) - 1) != count)
    {
        failures.push("nqueens");
    }

    let mut generator = SplitMix64(77);
    let mut keys: Vec<_> = (0..10_000).map(|_| generator.key()).collect();
    let mut sorted = keys.clone();
    sorted.sort_unstable();
    quicksort(&mut keys);
    if keys != sorted {
        failures.push("quicksort");
    }

    let n = 16;
    let mut a = vec![0.0; n * n];
    let mut b = vec![0.0; n * n];
    let mut c = vec![0.0; n * n];
    let mut generator = SplitMix64(99);
    for (aij, bij) in a.iter_mut().zip(&mut b) {
        *aij = generator.matrix_cell();
        *bij = generator.matrix_cell();
    }
    matmul(&a, &b, &mut c, n);
    if c.iter().enumerate().any(|(idx, &value)| {
        let i = idx / n;
        let j = idx % n;
        let mut sum = 0.0;
        for k in 0..n {
            sum += a[i * n + k] * b[k * n + j];
        }
        value != sum
    }) {
        failures.push("matmul");
    }

    let next = sattolo(1000, 1008);
    let (mut index, mut sum) = (0, 0);
    let mut cycle_ok = true;
    for step in 1..=next.len() {
        index = next[index] as usize;
        sum += index;
        if index == 0 && step < next.len() {
            cycle_ok = false;
        }
    }
    if !cycle_ok || index != 0 || sum != 499_500 {
        failures.push("sattolo");
    }

    if mandel_point(0.0, 0.0) != 256 || mandel_point(1.0, 1.0) != 2 {
        failures.push("mandelbrot");
    }
    failures
}

#[derive(Clone, Copy, Default)]
struct Checks {
    blocks: usize,
    mismatches: usize,
    first: u64,
    first_bad: u64,
}

impl Checks {
    fn record(&mut self, checksum: u64, expected: u64) {
        if self.blocks == 0 {
            self.first = checksum;
        }
        let want = if expected == 0 { self.first } else { expected };
        self.blocks += 1;
        if checksum != want {
            if self.mismatches == 0 {
                self.first_bad = checksum;
            }
            self.mismatches += 1;
        }
    }
}

struct Timing {
    median: f64,
    spread: f64,
}

impl Timing {
    fn new(mut times: [f64; TIMED_REPS]) -> Self {
        times.sort_unstable_by(f64::total_cmp);
        let median = times[TIMED_REPS / 2];
        Self {
            median,
            spread: (times[TIMED_REPS - 1] - times[0]) / median,
        }
    }

    fn ms_per_single_block(&self) -> f64 {
        self.median * 1000.0 / BLOCKS_SINGLE as f64
    }
}

struct Single {
    timing: Timing,
    checks: Checks,
}

fn measure_single() -> [Single; TEST_COUNT] {
    let mut workspace = Workspace::new();
    std::array::from_fn(|t| {
        let test = &TESTS[t];
        let mut checks = Checks::default();
        let mut times = [0.0; TIMED_REPS];
        for rep in 0..TOTAL_REPS {
            let start = Instant::now();
            for _ in 0..BLOCKS_SINGLE {
                checks.record(workspace.run_block(test), test.expected);
            }
            let elapsed = start.elapsed();
            if rep >= WARMUP_REPS {
                times[rep - WARMUP_REPS] = elapsed.as_micros() as f64 / 1e6;
            }
        }
        let timing = Timing::new(times);
        let _ = writeln!(
            io::stderr(),
            "[single {}/{TEST_COUNT}] {}: {} ms/block",
            t + 1,
            test.name,
            fixed(timing.ms_per_single_block(), 2),
        );
        Single { timing, checks }
    })
}

#[derive(Default)]
#[repr(align(64))]
struct WorkerStats {
    blocks: AtomicUsize,
    mismatches: AtomicUsize,
    first: AtomicU64,
    first_bad: AtomicU64,
}

impl WorkerStats {
    fn publish(&self, checks: Checks) {
        self.blocks.store(checks.blocks, Relaxed);
        self.mismatches.store(checks.mismatches, Relaxed);
        self.first.store(checks.first, Relaxed);
        self.first_bad.store(checks.first_bad, Relaxed);
    }

    fn read(&self) -> Checks {
        Checks {
            blocks: self.blocks.load(Relaxed),
            mismatches: self.mismatches.load(Relaxed),
            first: self.first.load(Relaxed),
            first_bad: self.first_bad.load(Relaxed),
        }
    }
}

struct Multi {
    timing: Timing,
    checksum: u64,
    mismatches: usize,
    first_bad: u64,
    min_blocks: usize,
    max_blocks: usize,
    consistent: bool,
}

struct Pool {
    start: Barrier,
    end: Barrier,
    test: AtomicUsize,
    total: AtomicUsize,
    next: AtomicUsize,
    stop: AtomicBool,
}

impl Pool {
    fn new(workers: usize) -> Self {
        Self {
            start: Barrier::new(workers + 1),
            end: Barrier::new(workers + 1),
            test: AtomicUsize::new(0),
            total: AtomicUsize::new(0),
            next: AtomicUsize::new(0),
            stop: AtomicBool::new(false),
        }
    }

    fn worker(&self, stats: &WorkerStats) {
        let mut workspace = Workspace::new();
        let mut cumulative = [Checks::default(); TEST_COUNT];
        loop {
            self.start.wait();
            if self.stop.load(Relaxed) {
                break;
            }
            let t = self.test.load(Relaxed);
            let total = self.total.load(Relaxed);
            let test = &TESTS[t];
            let checks = &mut cumulative[t];
            while self.next.fetch_add(1, Relaxed) < total {
                checks.record(workspace.run_block(test), test.expected);
            }
            stats.publish(*checks);
            self.end.wait();
        }
    }

    fn measure(&self, t: usize, stats: &[WorkerStats]) -> Multi {
        let total = BLOCKS_PER_WORKER * stats.len();
        let mut times = [0.0; TIMED_REPS];
        for rep in 0..TOTAL_REPS {
            self.test.store(t, Relaxed);
            self.total.store(total, Relaxed);
            self.next.store(0, Relaxed);
            let start = Instant::now();
            self.start.wait();
            self.end.wait();
            let elapsed = start.elapsed();
            if rep >= WARMUP_REPS {
                times[rep - WARMUP_REPS] = elapsed.as_micros() as f64 / 1e6;
            }
        }

        // The end barrier publishes all snapshots; workers await the next start.
        let mut result = Multi {
            timing: Timing::new(times),
            checksum: 0,
            mismatches: 0,
            first_bad: 0,
            min_blocks: usize::MAX,
            max_blocks: 0,
            consistent: true,
        };
        let mut first = None;
        let mut completed = 0;
        for worker in stats {
            let checks = worker.read();
            completed += checks.blocks;
            result.min_blocks = result.min_blocks.min(checks.blocks);
            result.max_blocks = result.max_blocks.max(checks.blocks);
            if result.mismatches == 0 && checks.mismatches != 0 {
                result.first_bad = checks.first_bad;
            }
            result.mismatches += checks.mismatches;
            if checks.blocks > 0 && *first.get_or_insert(checks.first) != checks.first {
                result.consistent = false;
            }
        }
        result.checksum = first.unwrap_or(0);
        result.consistent &= completed == total * TOTAL_REPS;
        result
    }
}

fn measure_multi(workers: usize) -> io::Result<[Multi; TEST_COUNT]> {
    let pool = Pool::new(workers);
    let stats: Vec<_> = (0..workers).map(|_| WorkerStats::default()).collect();
    // A partial pool must never enter the fixed-size start barrier.
    let launched = OnceLock::new();
    thread::scope(|scope| {
        for worker_stats in &stats {
            let (pool, launched) = (&pool, &launched);
            if let Err(error) = thread::Builder::new().spawn_scoped(scope, move || {
                if *launched.wait() {
                    pool.worker(worker_stats);
                }
            }) {
                let _ = launched.set(false);
                return Err(error);
            }
        }
        let _ = launched.set(true);
        let results = std::array::from_fn(|t| {
            let result = pool.measure(t, &stats);
            let _ = writeln!(
                io::stderr(),
                "[multi {}/{TEST_COUNT}] {}: {} s/rep",
                t + 1,
                TESTS[t].name,
                fixed(result.timing.median, 3),
            );
            result
        });
        pool.stop.store(true, Relaxed);
        pool.start.wait();
        Ok(results)
    })
}

#[cfg(unix)]
fn command_text(program: &str, args: &[&str]) -> Option<String> {
    let output = Command::new(program)
        .args(args)
        .env("LC_ALL", "C")
        .output()
        .ok()?;
    output
        .status
        .success()
        .then(|| String::from_utf8_lossy(&output.stdout).trim().to_owned())
}

#[cfg(unix)]
fn uname() -> String {
    if let Some(system) = command_text("uname", &["-snrm"]) {
        return system;
    }
    let os = env::consts::OS;
    let kernel_version = command_text("uname", &["-srv"]).or_else(|| {
        let kernel = fs::read_to_string("/proc/sys/kernel/ostype").ok()?;
        let release = fs::read_to_string("/proc/sys/kernel/osrelease").ok()?;
        let version = fs::read_to_string("/proc/sys/kernel/version").ok()?;
        Some(format!(
            "{} {} {}",
            kernel.trim(),
            release.trim(),
            version.trim()
        ))
    });
    format!("{os} {}", kernel_version.as_deref().unwrap_or("unknown"))
}

#[cfg(unix)]
fn cpu_model() -> String {
    let cpuinfo = fs::read_to_string("/proc/cpuinfo").unwrap_or_default();
    let (mut hardware, mut part) = (None, None);
    for line in cpuinfo.lines() {
        let Some((key, value)) = line.split_once(':') else {
            continue;
        };
        let value = value.trim();
        if value.is_empty() {
            continue;
        }
        match key.trim().to_ascii_lowercase().as_str() {
            "model name" => return value.to_owned(),
            "hardware" => {
                hardware.get_or_insert(value);
            }
            "cpu part" => {
                part.get_or_insert(value);
            }
            _ => {}
        }
    }
    if let Some(output) = command_text("lscpu", &[]) {
        for name in output
            .lines()
            .filter_map(|line| line.strip_prefix("Model name:"))
        {
            let name = name.trim();
            if !name.is_empty() && name != "-" {
                return name.to_owned();
            }
        }
    }
    for key in ["machdep.cpu.brand_string", "hw.model"] {
        if let Some(model) = command_text("sysctl", &["-n", key]).filter(|text| !text.is_empty()) {
            return model;
        }
    }
    if let Some(hardware) = hardware {
        hardware.to_owned()
    } else if let Some(part) = part {
        format!("CPU part {part}")
    } else {
        "unknown".to_owned()
    }
}

#[cfg(windows)]
fn windows_command(program: &str, args: &[&str]) -> Option<String> {
    let system_root = PathBuf::from(env::var_os("SystemRoot")?);
    if !system_root.is_absolute() {
        return None;
    }
    let output = Command::new(system_root.join("System32").join(program))
        .args(args)
        .output()
        .ok()?;
    output
        .status
        .success()
        .then(|| String::from_utf8_lossy(&output.stdout).into_owned())
}

#[cfg(windows)]
fn uname() -> String {
    let version = windows_command("cmd.exe", &["/d", "/c", "ver"])
        .and_then(|text| first_nonempty_line(&text));
    format!(
        "{} {}",
        version.as_deref().unwrap_or("Windows"),
        env::consts::ARCH
    )
}

#[cfg(windows)]
fn first_nonempty_line(text: &str) -> Option<String> {
    text.lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .map(str::to_owned)
}

#[cfg(windows)]
fn cpu_model() -> String {
    let model = windows_command(
        "reg.exe",
        &[
            "query",
            r"HKLM\HARDWARE\DESCRIPTION\System\CentralProcessor\0",
            "/v",
            "ProcessorNameString",
        ],
    )
    .and_then(|text| {
        text.lines().find_map(|line| {
            let (name, value) = line.split_once("REG_SZ")?;
            let value = value.trim();
            (name.trim() == "ProcessorNameString" && !value.is_empty()).then(|| value.to_owned())
        })
    });
    model
        .or_else(|| first_nonempty_line(&env::var("PROCESSOR_IDENTIFIER").ok()?))
        .unwrap_or_else(|| env::consts::ARCH.to_owned())
}

fn print_header(out: &mut impl Write, workers: usize) -> io::Result<()> {
    let build = if cfg!(debug_assertions) {
        "debug (not comparable: use cargo build --release)"
    } else {
        env!("CPUBENCH_BUILD")
    };
    writeln!(out, "CPU Benchmark {VERSION} — Rust")?;
    writeln!(
        out,
        "Runtime : Rust {} | build={build}",
        env!("RUSTC_VERSION")
    )?;
    writeln!(out, "System  : {}", uname())?;
    writeln!(out, "CPU     : {}", cpu_model())?;
    writeln!(
        out,
        "Threads : logical CPUs {workers} | MT workers {workers} | blocks ST {BLOCKS_SINGLE}, MT {BLOCKS_PER_WORKER}/worker | reps {WARMUP_REPS} warm-up + {TIMED_REPS} timed (median)"
    )?;
    writeln!(
        out,
        "Notes   : std::thread::scope workers | atomic block counter"
    )
}

fn fixed(value: f64, decimals: usize) -> String {
    // Round exact ties upward for these nonnegative values. Detect the
    // binary-representable ties without multiplying by a rounded power of ten.
    let scaled = value * f64::from(1 << (decimals + 1));
    let value = if scaled % 2.0 == 1.0 {
        value.next_up()
    } else {
        value
    };
    format!("{value:.decimals$}")
}

fn format_bytes(score: u64) -> String {
    const UNITS: [&str; 7] = ["B", "KB", "MB", "GB", "TB", "PB", "EB"];
    if score < 1000 {
        return format!("{score} B");
    }
    let mut value = score as f64;
    let mut unit = 0;
    while value >= 1000.0 && unit < UNITS.len() - 1 {
        value /= 1000.0;
        unit += 1;
    }
    let mut text = fixed(value, 2);
    if text == "1000.00" && unit < UNITS.len() - 1 {
        value /= 1000.0;
        unit += 1;
        text = fixed(value, 2);
    }
    format!("{text} {}", UNITS[unit])
}

fn score_text(score: u64) -> String {
    let digits = score.to_string();
    let mut separated = String::new();
    for (i, digit) in digits.bytes().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            separated.push(',');
        }
        separated.push(char::from(digit));
    }
    format!("{} ({separated})", format_bytes(score))
}

struct Row {
    single: Single,
    multi: Multi,
    single_points: f64,
    multi_points: f64,
    status: &'static str,
}

impl Row {
    fn new(test: &Test, single: Single, multi: Multi, workers: usize) -> Self {
        let single_points = 1e9 * (BLOCKS_SINGLE as f64 / single.timing.median) / test.reference;
        let multi_points =
            1e9 * ((BLOCKS_PER_WORKER * workers) as f64 / multi.timing.median) / test.reference;
        let frozen = test.expected != 0;
        let matches = single.checks.blocks == BLOCKS_SINGLE * TOTAL_REPS
            && single.checks.mismatches == 0
            && multi.mismatches == 0
            && multi.consistent
            && multi.checksum == single.checks.first
            && (!frozen || single.checks.first == test.expected);
        let status = if !matches {
            "MISMATCH"
        } else if !frozen {
            "UNSET"
        } else if single.timing.spread > NOISY_SPREAD || multi.timing.spread > NOISY_SPREAD {
            "NOISY"
        } else {
            "OK"
        };
        Self {
            single,
            multi,
            single_points,
            multi_points,
            status,
        }
    }
}

fn print_table(out: &mut impl Write, rows: &[Row; TEST_COUNT]) -> io::Result<()> {
    writeln!(
        out,
        "{:<14}{:>10}{:>12}{:>10}{:>12}{:>8}{:>9}{:>14}  {:<16}  status",
        "Test",
        "ST ms/blk",
        "ST points",
        "MT s/rep",
        "MT points",
        "MT/ST",
        "blk/wkr",
        "spread ST/MT",
        "checksum",
    )?;
    for (test, row) in TESTS.iter().zip(rows) {
        let st = &row.single.timing;
        let mt = &row.multi.timing;
        let speedup = format!("{}x", fixed(row.multi_points / row.single_points, 2));
        let blocks = format!("{}-{}", row.multi.min_blocks, row.multi.max_blocks);
        let spread = format!(
            "{}%/{}%",
            fixed(st.spread * 100.0, 1),
            fixed(mt.spread * 100.0, 1)
        );
        writeln!(
            out,
            "{:<14}{:>10}{:>12}{:>10}{:>12}{speedup:>8}{blocks:>9}{spread:>14}  {:016x}  {}",
            test.name,
            fixed(st.ms_per_single_block(), 2),
            format_bytes(row.single_points.round() as u64),
            fixed(mt.median, 3),
            format_bytes(row.multi_points.round() as u64),
            row.single.checks.first,
            row.status,
        )?;
    }
    Ok(())
}

fn score(points: impl Iterator<Item = f64>) -> u64 {
    (points.map(f64::ln).sum::<f64>() / TEST_COUNT as f64)
        .exp()
        .round() as u64
}

fn benchmark() -> io::Result<bool> {
    let workers = thread::available_parallelism()?.get();
    let clock = Instant::now();
    let mut out = io::stdout().lock();
    print_header(&mut out, workers)?;
    let failures = self_tests();
    if failures.is_empty() {
        writeln!(out, "Self-tests: PASS 8/8")?;
    } else {
        writeln!(out, "Self-tests: FAIL ({})", failures.join(", "))?;
    }
    out.flush()?;

    let single = measure_single();
    let multi = measure_multi(workers)?;
    let mut pairs = single.into_iter().zip(multi);
    let rows = std::array::from_fn(|t| {
        let (single, multi) = pairs.next().expect("one result per test");
        Row::new(&TESTS[t], single, multi, workers)
    });
    let single = score(rows.iter().map(|row| row.single_points));
    let multi = score(rows.iter().map(|row| row.multi_points));
    let total = single + multi;
    let valid = failures.is_empty() && rows.iter().all(|row| matches!(row.status, "OK" | "NOISY"));
    let noisy: Vec<_> = TESTS
        .iter()
        .zip(&rows)
        .filter_map(|(test, row)| (row.status == "NOISY").then_some(test.name))
        .collect();
    let warnings = if noisy.is_empty() {
        "none".to_owned()
    } else {
        format!("NOISY {}", noisy.join(", "))
    };

    for (test, row) in TESTS.iter().zip(&rows) {
        if row.status == "MISMATCH" {
            let st = &row.single.checks;
            let mt = &row.multi;
            let _ = writeln!(
                io::stderr(),
                "{}: expected {:016x}, first ST {:016x}, first MT {:016x}",
                test.name,
                test.expected,
                st.first,
                mt.checksum,
            );
            if st.mismatches != 0 {
                let _ = writeln!(
                    io::stderr(),
                    "{}: {} ST mismatches, first {:016x}",
                    test.name,
                    st.mismatches,
                    st.first_bad,
                );
            }
            if mt.mismatches != 0 {
                let _ = writeln!(
                    io::stderr(),
                    "{}: {} MT mismatches, first {:016x}",
                    test.name,
                    mt.mismatches,
                    mt.first_bad,
                );
            }
        }
    }
    print_table(&mut out, &rows)?;
    writeln!(out, "Single-thread score : {}", score_text(single))?;
    writeln!(out, "Multi-thread score  : {}", score_text(multi))?;
    writeln!(out, "Total score         : {}", score_text(total))?;
    let validity = if valid { "VALID" } else { "INVALID" };
    writeln!(out, "Validity : {validity} | warnings: {warnings}")?;
    let elapsed = fixed(clock.elapsed().as_millis() as f64 / 1000.0, 1);
    writeln!(out, "Elapsed  : {elapsed} s")?;
    writeln!(
        out,
        "RESULT lang=rust version={VERSION} workers={workers} single={single} multi={multi} total={total} valid={}",
        u8::from(valid),
    )?;
    out.flush()?;
    Ok(valid)
}

fn main() -> ExitCode {
    std::panic::set_hook(Box::new(|info| {
        let _ = writeln!(io::stderr(), "CPU Benchmark failed: {info}");
        std::process::exit(2);
    }));
    match benchmark() {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::from(1),
        Err(error) => {
            let _ = writeln!(io::stderr(), "CPU Benchmark failed: {error}");
            ExitCode::from(2)
        }
    }
}

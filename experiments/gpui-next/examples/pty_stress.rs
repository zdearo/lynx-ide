//! Linux PTY/parser/snapshot benchmark for the actual GPUI Next terminal backend.
//! No GUI, file mutations outside a temporary profile, network or provider account.

#[cfg(not(target_os = "linux"))]
fn main() -> std::process::ExitCode {
    eprintln!("pty_stress requires Linux (/proc and stty)");
    std::process::ExitCode::FAILURE
}

#[cfg(target_os = "linux")]
mod linux {
    use anyhow::{Context, Result, bail, ensure};
    use lynx_gpui_next::terminal::{TerminalFrame, TerminalSession};
    use serde_json::{Value, json};
    use std::{
        collections::BTreeMap,
        env, fs,
        io::{self, BufRead, Write},
        path::Path,
        process::{Command, Stdio},
        thread,
        time::{Duration, Instant},
    };

    const TIMEOUT: Duration = Duration::from_secs(15);
    const POLL: Duration = Duration::from_millis(12);
    const COUNTS: [usize; 4] = [1, 8, 24, 100];

    #[derive(Clone, Copy)]
    struct Options {
        rounds: usize,
        rate: u32,
        seconds: u32,
    }

    pub fn run() -> Result<()> {
        let args: Vec<String> = env::args().skip(1).collect();
        if args.first().map(String::as_str) == Some("--producer") {
            ensure!(args.len() == 5, "invalid producer options");
            return producer(
                args[1].parse()?,
                args[2].parse()?,
                args[3].parse()?,
                args[4].parse()?,
            );
        }

        if args.iter().any(|arg| arg == "--help") {
            println!(
                "Usage: pty_stress [--rounds 3] [--rate 20] [--seconds 2] [--count 1|8|24|100]"
            );
            return Ok(());
        }
        ensure!(args.len() % 2 == 0, "expected flag/value pairs");
        let mut options = Options {
            rounds: 3,
            rate: 20,
            seconds: 2,
        };
        let mut only = None;
        for pair in args.chunks_exact(2) {
            match pair[0].as_str() {
                "--rounds" => options.rounds = pair[1].parse()?,
                "--rate" => options.rate = pair[1].parse()?,
                "--seconds" => options.seconds = pair[1].parse()?,
                "--count" => only = Some(pair[1].parse::<usize>()?),
                other => bail!("unknown option {other}"),
            }
        }
        ensure!((1..=10).contains(&options.rounds), "rounds must be 1–10");
        ensure!(options.rate <= 100, "rate must be 0–100");
        ensure!((1..=10).contains(&options.seconds), "seconds must be 1–10");
        ensure!(
            only.is_none_or(|count| COUNTS.contains(&count)),
            "unsupported PTY count"
        );
        let mut failed = false;
        for count in COUNTS
            .into_iter()
            .filter(|&count| only.is_none_or(|n| n == count))
        {
            for round in 1..=options.rounds {
                match bench(count, round, options) {
                    Ok(row) => println!("{row}"),
                    Err(error) => {
                        println!(
                            "{}",
                            json!({
                                "kind": "trial_error", "count": count, "round": round,
                                "rate_hz": options.rate, "active_s": options.seconds,
                                "error": format!("{error:#}"),
                            })
                        );
                        failed = true;
                    }
                }
            }
        }
        ensure!(!failed, "one or more benchmark trials failed (see JSONL)");
        Ok(())
    }

    fn tag(kind: &str, id: usize) -> String {
        format!("BENCH-{kind}-{id:03}")
    }

    fn tag_line(kind: &str, id: usize) -> String {
        format!("{}\r\n", tag(kind, id))
    }

    fn row(id: usize, n: u32) -> String {
        format!(
            "\x1b[36m[{id:03}/{n:05}]\x1b[0m checking synthetic worktree stdout\r\n\
             \x1b[90m  status: stable · no remote work\x1b[0m\r\n"
        )
    }

    fn producer(id: usize, rate: u32, seconds: u32, rows: u32) -> Result<()> {
        let status = Command::new("stty")
            .args(["-echo", "-onlcr"])
            .stdin(Stdio::inherit())
            .status()
            .context("run stty on the producer PTY")?;
        ensure!(status.success(), "stty failed");
        let mut out = io::stdout().lock();
        let mut input = io::stdin().lock();
        out.write_all(tag_line("READY", id).as_bytes())?;
        out.flush()?;
        read_exact_command(&mut input, "GO")?;
        let start = Instant::now();
        if rate > 0 {
            let interval = Duration::from_secs_f64(1.0 / f64::from(rate));
            for seq in 0..rows {
                sleep_until(start + interval * seq);
                out.write_all(row(id, seq).as_bytes())?;
                out.flush()?;
            }
        }
        sleep_until(start + Duration::from_secs(u64::from(seconds)));
        out.write_all(tag_line("END", id).as_bytes())?;
        out.flush()?;
        read_exact_command(&mut input, "CHECK")?;
        out.write_all(tag_line("ACK", id).as_bytes())?;
        out.flush()?;
        Ok(())
    }

    fn read_exact_command(input: &mut impl BufRead, expect: &str) -> Result<()> {
        let mut line = String::new();
        input.read_line(&mut line)?;
        ensure!(line.trim() == expect, "unexpected producer control message");
        Ok(())
    }

    fn sleep_until(t: Instant) {
        if let Some(remaining) = t.checked_duration_since(Instant::now()) {
            thread::sleep(remaining);
        }
    }

    fn expected_bytes(id: usize, blocks: u32, include_ack: bool) -> u64 {
        let start_end = tag_line("READY", id).len() + tag_line("END", id).len();
        let ack = if include_ack {
            tag_line("ACK", id).len()
        } else {
            0
        };
        let payload: usize = (0..blocks).map(|n| row(id, n).len()).sum();
        (start_end + ack + payload) as u64
    }

    fn ms(t: Duration) -> f64 {
        t.as_secs_f64() * 1000.0
    }

    fn has(frame: &TerminalFrame, marker: &str) -> bool {
        frame.rows.iter().any(|row| row.contains(marker))
    }

    fn last_block_seen(frame: &TerminalFrame, id: usize, blocks: u32) -> bool {
        blocks == 0 || has(frame, &format!("[{id:03}/{:05}]", blocks - 1))
    }

    fn percentile(mut values: Vec<f64>, p: f64) -> Option<f64> {
        if values.is_empty() {
            return None;
        }
        values.sort_by(f64::total_cmp);
        let rank = ((values.len() as f64 * p).ceil() as usize).max(1);
        Some(values[rank - 1])
    }

    fn metrics(values: Vec<f64>) -> Value {
        let max = values.iter().copied().reduce(f64::max);
        let n = values.len();
        json!({
            "samples": n,
            "p50_ms": percentile(values.clone(), 0.5),
            "p95_ms": percentile(values, 0.95),
            "max_ms": max
        })
    }

    fn ticks() -> Option<u64> {
        let stat = fs::read_to_string("/proc/self/stat").ok()?;
        let tail = stat.rsplit_once(')')?.1;
        let fields: Vec<_> = tail.split_whitespace().collect();
        let user: u64 = fields.get(11)?.parse().ok()?;
        let system: u64 = fields.get(12)?.parse().ok()?;
        user.checked_add(system)
    }

    fn hz() -> Option<u64> {
        let out = Command::new("getconf").arg("CLK_TCK").output().ok()?;
        if !out.status.success() {
            return None;
        }
        String::from_utf8(out.stdout).ok()?.trim().parse().ok()
    }

    fn pss_mib() -> Option<f64> {
        let text = fs::read_to_string("/proc/self/smaps_rollup").ok()?;
        let kib: u64 = text.lines().find_map(|line| {
            line.strip_prefix("Pss:")?
                .split_whitespace()
                .next()?
                .parse()
                .ok()
        })?;
        Some(kib as f64 / 1024.)
    }

    fn checkpoint<F>(sessions: &[TerminalSession], check: F) -> Result<Vec<Instant>>
    where
        F: Fn(usize, &TerminalFrame) -> bool,
    {
        let deadline = Instant::now() + TIMEOUT;
        let mut observed = vec![None; sessions.len()];
        while Instant::now() < deadline {
            for (id, session) in sessions.iter().enumerate() {
                if observed[id].is_none()
                    && session.snapshot().is_some_and(|frame| check(id, &frame))
                {
                    observed[id] = Some(Instant::now());
                }
            }
            if observed.iter().all(Option::is_some) {
                return observed
                    .into_iter()
                    .collect::<Option<_>>()
                    .context("missing timestamp");
            }
            thread::sleep(POLL);
        }
        let n = observed.iter().flatten().count();
        bail!(
            "backend checkpoint timed out: {n}/{} sessions matched",
            sessions.len()
        )
    }

    fn bench(count: usize, round: usize, options: Options) -> Result<Value> {
        let temp = env::temp_dir();
        ensure!(Path::new(&temp).is_dir(), "no temporary folder");
        let exe = env::current_exe()?
            .into_os_string()
            .into_string()
            .map_err(|_| anyhow::anyhow!("non-UTF-8 executable path"))?;
        let blocks = options.rate * options.seconds;
        let mut sessions = Vec::with_capacity(count);
        let mut spawn_starts = Vec::with_capacity(count);
        let time_zero = Instant::now();
        for id in 0..count {
            spawn_starts.push(Instant::now());
            sessions.push(
                TerminalSession::spawn(
                    &temp,
                    &exe,
                    &[
                        "--producer".into(),
                        id.to_string(),
                        options.rate.to_string(),
                        options.seconds.to_string(),
                        blocks.to_string(),
                    ],
                )
                .with_context(|| format!("spawn PTY {id}"))?,
            );
        }
        let ready = checkpoint(&sessions, |id, frame| has(frame, &tag("READY", id)))
            .context("cold startup")?;
        let clock_hz = hz();
        let mut peak_pss = pss_mib();
        let cpu_start = ticks();
        let active_start = Instant::now();
        let mut go = Vec::with_capacity(count);
        for (id, session) in sessions.iter().enumerate() {
            go.push(Instant::now());
            session
                .input(b"GO\n")
                .with_context(|| format!("start PTY {id} workload"))?;
        }
        let dispatch = active_start.elapsed();

        // Repeated viewport clone batches during output. This is CPU-side only.
        let sizes: Vec<_> = COUNTS.into_iter().filter(|&size| size <= count).collect();
        let mut batch_times = BTreeMap::<usize, Vec<f64>>::new();
        let mut batch_busy = BTreeMap::<usize, usize>::new();
        let mut end_results = vec![None; count];
        let mut first = vec![None; count];
        let mut sample = 0;
        let mut memory_due = Instant::now() + Duration::from_millis(150);
        let deadline = active_start + Duration::from_secs(u64::from(options.seconds)) + TIMEOUT;
        while Instant::now() < deadline && end_results.iter().any(Option::is_none) {
            let size = sizes[sample % sizes.len()];
            let start_row = (sample * 11) % count;
            let batch_start = Instant::now();
            let mut busy = 0;
            for offset in 0..size {
                let id = (offset + start_row) % count;
                if let Some(frame) = sessions[id].snapshot() {
                    std::hint::black_box(frame);
                } else {
                    busy += 1;
                }
            }
            batch_times
                .entry(size)
                .or_default()
                .push(ms(batch_start.elapsed()));
            *batch_busy.entry(size).or_default() += busy;
            for (id, session) in sessions.iter().enumerate() {
                if end_results[id].is_some() {
                    continue;
                }
                let ready_bytes = tag_line("READY", id).len() as u64;
                if let Some(frame) = session.snapshot() {
                    if first[id].is_none() && frame.output_bytes > ready_bytes && blocks > 0 {
                        first[id] = Some(ms(Instant::now().duration_since(go[id])));
                    }
                    if has(&frame, &tag("END", id)) {
                        end_results[id] = Some((
                            Instant::now(),
                            frame.output_bytes,
                            last_block_seen(&frame, id, blocks),
                        ));
                    }
                }
            }
            if Instant::now() >= memory_due {
                if let Some(value) = pss_mib() {
                    peak_pss = Some(peak_pss.map_or(value, |old| old.max(value)));
                }
                memory_due = Instant::now() + Duration::from_millis(150);
            }
            sample += 1;
            thread::sleep(POLL);
        }
        let active_secs = active_start.elapsed().as_secs_f64();
        let cpu_cores = ticks()
            .zip(cpu_start)
            .zip(clock_hz)
            .and_then(|((end, start), clock)| {
                end.checked_sub(start)
                    .filter(|_| clock > 0)
                    .map(|diff| diff as f64 / clock as f64 / active_secs)
            });
        let observed_files: Vec<_> = end_results
            .iter()
            .enumerate()
            .filter_map(|(id, result)| result.map(|(_, bytes, last)| (id, bytes, last)))
            .collect();
        ensure!(
            observed_files.len() == count,
            "stream timed out: {}/{} end markers; CPU {:?} cores; max PSS {:?} MiB",
            observed_files.len(),
            count,
            cpu_cores,
            peak_pss
        );
        let corrupted: Vec<_> = observed_files
            .iter()
            .filter_map(|&(id, bytes, last)| {
                let expected = expected_bytes(id, blocks, false);
                (expected != bytes || !last).then_some(json!({
                    "id": id, "expected_bytes": expected, "actual_bytes": bytes,
                    "parsed_final_block": last
                }))
            })
            .collect();
        ensure!(
            corrupted.is_empty(),
            "PTY stream integrity failed: {corrupted:?}"
        );

        let mut checks = Vec::with_capacity(count);
        for (id, session) in sessions.iter().enumerate() {
            checks.push(Instant::now());
            session
                .input(b"CHECK\n")
                .with_context(|| format!("probe keyboard input PTY {id}"))?;
        }
        let echo = checkpoint(&sessions, |id, frame| {
            has(frame, &tag("ACK", id)) && frame.output_bytes == expected_bytes(id, blocks, true)
        })
        .context("input-to-parsed-ACK")?;

        let batches: Vec<_> = batch_times
            .into_iter()
            .map(|(batch, times)| {
                let busy = batch_busy.get(&batch).copied().unwrap_or(0);
                let tries = times.len() * batch;
                json!({
                    "batch": batch, "elapsed": metrics(times),
                    "snapshots_attempted": tries, "snapshots_busy": busy
                })
            })
            .collect();
        let observed_bytes = observed_files
            .iter()
            .map(|&(_, bytes, _)| bytes)
            .sum::<u64>();
        let ready_deadline = ready.iter().max().context("no ready timestamps")?;
        Ok(json!({
            "kind": "native_runtime_trial",
            "count": count, "round": round, "rate_hz": options.rate, "active_s": options.seconds,
            "blocks_expected": u64::from(blocks) * count as u64,
            "bytes_ingested": observed_bytes,
            "end_markers": observed_files.len(),
            "parsed_final_blocks": observed_files.iter().filter(|&&(_,_,last)| last).count(),
            "ingested_byte_mismatches": corrupted.len(),
            "parsed_acks": echo.len(),
            "all_pty_ready_ms": ms(ready_deadline.duration_since(time_zero)),
            "cold_pty_ready_per_session": metrics(ready.into_iter().zip(spawn_starts).map(|(t,s)| ms(t.duration_since(s))).collect()),
            "start_dispatch_ms": ms(dispatch),
            "first_output_observed": metrics(first.into_iter().flatten().collect()),
            "input_to_parsed_ack": metrics(echo.into_iter().zip(checks).map(|(t,s)| ms(t.duration_since(s))).collect()),
            "viewport_clone_batches": batches,
            "active_elapsed_s": active_secs,
            "backend_peak_sampled_pss_mib": peak_pss,
            "backend_active_cpu_equiv_cores": cpu_cores,
            "poll_ms": POLL.as_millis(),
        }))
    }
}

#[cfg(target_os = "linux")]
fn main() -> anyhow::Result<()> {
    linux::run()
}

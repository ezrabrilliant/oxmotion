//! `cargo xtask bench`: how long exports take, compared with Remotion. See bench/README.md.

use std::error::Error;
use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde_json::{Value, json};
use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System};

type Result<T> = std::result::Result<T, Box<dyn Error>>;

const SCENES: [&str; 3] = ["simple-spring", "layer-heavy", "kinetic-text"];

/// The frames that the comparison pictures show.
const SHOWN: [u32; 3] = [30, 165, 299];

/// The frame that is measured as a picture. Everything of the scenes is there, unlike in the
/// first frame.
const STILL: u32 = 165;

/// How often the memory of the running programs is read.
const SAMPLE: Duration = Duration::from_millis(50);

struct Options {
    /// How many runs the medians are made of.
    runs: usize,
    /// What the files with the results are called, after the date.
    name: String,
}

/// Where everything is.
struct Bench {
    root: PathBuf,
    /// For videos and other files that are thrown away.
    out: PathBuf,
    oxmotion: PathBuf,
    frames: PathBuf,
    remotion: PathBuf,
}

/// How Remotion renders a scene fastest on this machine.
#[derive(Clone, Copy)]
struct Setting {
    concurrency: usize,
    /// Chrome's way to the GPU; `None` leaves the choice to Remotion and Chrome.
    gl: Option<&'static str>,
}

pub fn run(arguments: impl Iterator<Item = String>) -> Result<()> {
    let options = parse(arguments)?;
    let bench = Bench::prepare()?;
    let mut system = System::new_all()?;
    let machine = machine(&system, &bench)?;
    eprintln!("Bundling");
    let bundling = bench.bundling()?;
    let mut scenes = Vec::new();
    for scene in SCENES {
        scenes.push(bench.scene(scene, options.runs, &mut system)?);
    }
    let results = json!({
        "date": today(),
        "machine": machine,
        "versions": bench.versions()?,
        "runs": options.runs,
        "bundling": bundling,
        "scenes": scenes,
    });

    let folder = bench.root.join("bench/results");
    fs::create_dir_all(&folder)?;
    let base = format!("{}-{}", today(), options.name);
    fs::write(
        folder.join(format!("{base}.json")),
        serde_json::to_string_pretty(&results)? + "\n",
    )?;
    for scene in SCENES {
        bench.picture(scene, &folder.join(format!("{base}-{scene}.jpg")))?;
    }
    let report = report(&results, &base);
    fs::write(folder.join(format!("{base}.md")), &report)?;
    println!("{report}");
    Ok(())
}

fn parse(mut arguments: impl Iterator<Item = String>) -> Result<Options> {
    let mut options = Options {
        runs: 5,
        name: String::new(),
    };
    while let Some(argument) = arguments.next() {
        let mut value = || arguments.next().ok_or(format!("{argument} needs a value"));
        match argument.as_str() {
            "--runs" => options.runs = value()?.parse()?,
            "--name" => options.name = value()?,
            _ => return Err(format!("unknown option {argument}").into()),
        }
    }
    if options.name.is_empty() || options.runs == 0 {
        return Err("usage: cargo xtask bench --name <machine> [--runs <n>]".into());
    }
    Ok(options)
}

impl Bench {
    /// Builds oxmotion and installs Remotion.
    fn prepare() -> Result<Self> {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .ok_or("xtask is in the repo")?
            .to_path_buf();
        eprintln!("Building oxmotion");
        let cargo = || {
            let mut command = Command::new(env!("CARGO"));
            command
                .current_dir(&root)
                .args(["build", "--release", "--locked"]);
            command
        };
        check(cargo().args(["--package", "oxmotion"]))?;
        check(cargo().args(["--package", "oxmotion-render", "--example", "frames"]))?;
        let target = target_folder(&root)?;
        let remotion = root.join("bench/remotion");
        let wanted = json(&remotion.join("package.json"))?["dependencies"]["remotion"].take();
        let installed = installed(&remotion).unwrap_or_default();
        if installed != wanted {
            eprintln!("Installing Remotion");
            check(program("npm").arg("ci").current_dir(&remotion))?;
        }
        let out = target.join("bench");
        fs::create_dir_all(&out)?;
        let exe = std::env::consts::EXE_SUFFIX;
        let script = if cfg!(windows) {
            "remotion.cmd"
        } else {
            "remotion"
        };
        let bench = Bench {
            oxmotion: target.join(format!("release/oxmotion{exe}")),
            frames: target.join(format!("release/examples/frames{exe}")),
            remotion: remotion.join("node_modules/.bin").join(script),
            root,
            out,
        };
        check(&mut bench.remotion(["browser", "ensure"]))?;
        Ok(bench)
    }

    fn remotion<const N: usize>(&self, arguments: [&str; N]) -> Command {
        let mut command = Command::new(&self.remotion);
        command
            .current_dir(self.root.join("bench/remotion"))
            .args(arguments);
        command
    }

    fn public(&self) -> OsString {
        let mut option = OsString::from("--public-dir=");
        option.push(self.root.join("crates/oxmotion-scene/assets"));
        option
    }

    /// Remotion's preparation of a project, which its renders need. Renders from the sources
    /// do it themselves, and keep the result for the next time.
    fn bundling(&self) -> Result<Value> {
        let cache = self.root.join("bench/remotion/node_modules/.cache");
        if cache.exists() {
            fs::remove_dir_all(cache)?;
        }
        let mut times = Vec::new();
        for _ in 0..3 {
            let mut command = self.remotion(["bundle", "src/index.tsx", "--out-dir"]);
            command.arg(self.bundle()).arg(self.public());
            times.push(time(&mut command)?);
        }
        Ok(json!({ "first": times[0], "again": times[2] }))
    }

    fn bundle(&self) -> PathBuf {
        self.out.join("bundle")
    }

    fn video(&self, scene: &str, tool: &str) -> PathBuf {
        self.out.join(format!("{scene}-{tool}.mp4"))
    }

    /// The same encoder settings as oxmotion's, from a finished bundle.
    fn remotion_render(&self, scene: &str, setting: Setting) -> Command {
        let mut command = self.remotion(["render"]);
        command
            .arg(self.bundle())
            .arg(scene)
            .arg(self.video(scene, "remotion"))
            .args(["--codec=h264", "--crf=18", "--x264-preset=medium"])
            .args(["--pixel-format=yuv420p", "--color-space=bt709", "--muted"])
            .arg(format!("--concurrency={}", setting.concurrency))
            .args(setting.gl.map(|gl| format!("--gl={gl}")));
        command
    }

    fn remotion_still(&self, scene: &str, output: &Path, gl: Option<&str>) -> Command {
        let mut command = self.remotion(["still"]);
        command
            .arg(self.bundle())
            .arg(scene)
            .arg(output)
            .arg(format!("--frame={STILL}"))
            .args(gl.map(|gl| format!("--gl={gl}")));
        command
    }

    fn oxmotion(&self, arguments: [&str; 2], output: &Path, gpu: bool) -> Command {
        let mut command = Command::new(&self.oxmotion);
        command
            .current_dir(self.root.join("bench/oxmotion"))
            .args(arguments)
            .arg("--output")
            .arg(output)
            .args(gpu.then_some("--gpu"));
        command
    }

    fn oxmotion_render(&self, scene: &str, gpu: bool) -> Command {
        let video = self.video(scene, if gpu { "gpu" } else { "cpu" });
        self.oxmotion(["render", scene], &video, gpu)
    }

    fn oxmotion_still(&self, scene: &str, output: &Path, gpu: bool) -> Command {
        let mut command = self.oxmotion(["still", scene], output, gpu);
        command.arg(format!("--frame={STILL}"));
        command
    }

    fn frames(&self, scene: &str) -> Command {
        let mut command = Command::new(&self.frames);
        command
            .arg(self.root.join("bench/oxmotion"))
            .arg(scene)
            .stdout(Stdio::piped());
        command
    }

    /// The fastest setting for Remotion, and what each one took. Settings that don't work on
    /// this machine, such as a way to a GPU that isn't there, are left out.
    fn search(&self, scene: &str) -> Result<(Setting, Vec<Value>)> {
        let threads = std::thread::available_parallelism()?.get();
        let mut tried = Vec::new();
        let mut best: Option<(f64, Setting)> = None;
        let mut problem = None;
        for gl in [None, Some("angle")] {
            for concurrency in [threads / 4, threads / 2, threads - 1] {
                let concurrency = concurrency.max(1);
                let setting = Setting { concurrency, gl };
                let name = format!("concurrency {concurrency}, gl {}", gl.unwrap_or("default"));
                let seconds = match time(&mut self.remotion_render(scene, setting)) {
                    Ok(seconds) => seconds,
                    Err(error) => {
                        eprintln!("  Remotion failed with {name}");
                        tried
                            .push(json!({ "concurrency": concurrency, "gl": gl, "seconds": null }));
                        problem = Some(error);
                        continue;
                    }
                };
                eprintln!("  Remotion with {name}: {seconds:.1} s");
                tried.push(json!({ "concurrency": concurrency, "gl": gl, "seconds": seconds }));
                if best.is_none_or(|(fastest, _)| seconds < fastest) {
                    best = Some((seconds, setting));
                }
            }
        }
        match (best, problem) {
            (Some((_, setting)), _) => Ok((setting, tried)),
            (None, Some(error)) => Err(error),
            (None, None) => Err("nothing was tried".into()),
        }
    }

    fn scene(&self, scene: &str, runs: usize, system: &mut System) -> Result<Value> {
        eprintln!("{scene}");
        let (setting, tried) = self.search(scene)?;
        let mut exports: [Vec<f64>; 3] = Default::default();
        // The tools take turns, so that a slow minute of the machine hits all of them. The
        // first round only fills the caches.
        for round in 0..=runs {
            let times = [
                time(&mut self.remotion_render(scene, setting))?,
                time(&mut self.oxmotion_render(scene, false))?,
                time(&mut self.oxmotion_render(scene, true))?,
            ];
            if round > 0 {
                eprintln!(
                    "  {round}: Remotion {:.2} s, oxmotion {:.2} s, with --gpu {:.2} s",
                    times[0], times[1], times[2]
                );
                for (all, seconds) in exports.iter_mut().zip(times) {
                    all.push(seconds);
                }
            }
        }

        // Not part of the timed runs, because reading the memory takes time too.
        let memory = [
            memory(&mut self.remotion_render(scene, setting), system)?,
            memory(&mut self.oxmotion_render(scene, false), system)?,
            memory(&mut self.oxmotion_render(scene, true), system)?,
        ];
        let still = self.out.join("still.png");
        let stills = [
            median_of(runs, || {
                time(&mut self.remotion_still(scene, &still, setting.gl))
            })?,
            median_of(runs, || {
                time(&mut self.oxmotion_still(scene, &still, false))
            })?,
            median_of(runs, || time(&mut self.oxmotion_still(scene, &still, true)))?,
        ];
        let drawing = [
            median_of(runs, || printed(&mut self.frames(scene)))?,
            median_of(runs, || printed(self.frames(scene).arg("--gpu")))?,
        ];
        let encoded = self.out.join("encoded.mp4");
        let encoding = median_of(runs, || {
            printed(self.frames(scene).arg("--encode").arg(&encoded))
        })?;

        let tool = |i: usize| {
            json!({
                "export": median(&exports[i]),
                "exports": exports[i],
                "still": stills[i],
                "memory_mb": memory[i],
            })
        };
        let (mut remotion, mut cpu, mut gpu) = (tool(0), tool(1), tool(2));
        remotion["concurrency"] = json!(setting.concurrency);
        remotion["gl"] = json!(setting.gl);
        remotion["tried"] = json!(tried);
        cpu["drawing"] = json!(drawing[0]);
        gpu["drawing"] = json!(drawing[1]);
        Ok(json!({
            "scene": scene,
            "remotion": remotion,
            "oxmotion": cpu,
            "oxmotion_gpu": gpu,
            "encoding": encoding,
        }))
    }

    /// Frames of both videos side by side, oxmotion on the left.
    fn picture(&self, scene: &str, output: &Path) -> Result<()> {
        let chosen = SHOWN.map(|frame| format!("eq(n,{frame})")).join("+");
        let sheet = format!("select='{chosen}',scale=640:-1,tile=1x{}", SHOWN.len());
        check(
            Command::new("ffmpeg")
                .args(["-v", "error", "-y", "-i"])
                .arg(self.video(scene, "cpu"))
                .arg("-i")
                .arg(self.video(scene, "remotion"))
                .arg("-filter_complex")
                .arg(format!("[0:v]{sheet}[a];[1:v]{sheet}[b];[a][b]hstack"))
                .args(["-frames:v", "1", "-q:v", "3"])
                .arg(output),
        )
    }

    /// The commit that is measured, with `-dirty` if a file was changed since. Earlier results
    /// don't count.
    fn commit(&self) -> Result<String> {
        let git = |arguments: &[&str]| {
            output(Command::new("git").args(arguments).current_dir(&self.root))
        };
        let commit = git(&["rev-parse", "--short", "HEAD"])?;
        let changes = git(&["status", "--porcelain", "--", ".", ":!bench/results"])?;
        let dirty = if changes.is_empty() { "" } else { "-dirty" };
        Ok(format!("{}{dirty}", commit.trim()))
    }

    fn versions(&self) -> Result<Value> {
        let first_line = |text: String| text.lines().next().unwrap_or_default().to_string();
        // Its own copy, which is not the one on the PATH.
        let ffmpeg = output(&mut self.remotion(["ffmpeg", "-version"]))?;
        let ffmpeg = ffmpeg
            .lines()
            .find(|line| line.starts_with("ffmpeg version"));
        let browsers = self
            .root
            .join("bench/remotion/node_modules/.remotion/chrome-headless-shell");
        let chrome = fs::read_dir(browsers)
            .ok()
            .and_then(|mut folders| folders.next()?.ok())
            .map(|folder| folder.file_name().to_string_lossy().into_owned());
        Ok(json!({
            "oxmotion": self.commit()?,
            "ffmpeg": first_line(output(Command::new("ffmpeg").arg("-version"))?),
            "remotion": installed(&self.root.join("bench/remotion"))?,
            "remotion_ffmpeg": ffmpeg,
            "remotion_chrome": chrome,
            "node": first_line(output(Command::new("node").arg("--version"))?),
        }))
    }
}

/// The version of Remotion in a project.
fn installed(project: &Path) -> Result<Value> {
    Ok(json(&project.join("node_modules/remotion/package.json"))?["version"].take())
}

fn json(file: &Path) -> Result<Value> {
    Ok(serde_json::from_str(&fs::read_to_string(file)?)?)
}

fn machine(system: &System, bench: &Bench) -> Result<Value> {
    // oxmotion names the GPU it draws on.
    let still = bench.out.join("still.png");
    let named = bench
        .oxmotion(["still", SCENES[0]], &still, true)
        .stdout(Stdio::null())
        .output()?;
    let stderr = String::from_utf8_lossy(&named.stderr).into_owned();
    let gpu = stderr.lines().find_map(|line| line.strip_prefix("GPU: "));
    Ok(json!({
        "cpu": system.cpus().first().map(|cpu| cpu.brand().trim()),
        "threads": std::thread::available_parallelism()?.get(),
        "memory_gb": (system.total_memory() as f64 / f64::from(1 << 30)).round(),
        "gpu": gpu.ok_or_else(|| format!("no GPU: {stderr}"))?,
        "os": System::long_os_version()?,
    }))
}

/// The time from the start of a program to its end, in seconds.
fn time(command: &mut Command) -> Result<f64> {
    let start = Instant::now();
    check(command)?;
    Ok(start.elapsed().as_secs_f64())
}

/// Runs a program. What it prints is only shown if it fails.
fn check(command: &mut Command) -> Result<()> {
    output(command).map(drop)
}

/// Runs a program and returns what it prints.
fn output(command: &mut Command) -> Result<String> {
    let output = command
        .stdin(Stdio::null())
        .output()
        .map_err(|error| format!("can't run {}: {error}", command.get_program().display()))?;
    let text = String::from_utf8_lossy(&output.stdout).into_owned();
    if output.status.success() {
        return Ok(text);
    }
    let errors = String::from_utf8_lossy(&output.stderr);
    Err(format!("{command:?} failed:\n{text}{errors}").into())
}

/// The number that a program prints.
fn printed(command: &mut Command) -> Result<f64> {
    Ok(output(command)?.trim().parse()?)
}

/// The most memory that a program and all programs it starts use at one time, in MB.
fn memory(command: &mut Command, system: &mut System) -> Result<u64> {
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    let mut most = 0;
    let status = loop {
        if let Some(status) = child.try_wait()? {
            break status;
        }
        most = most.max(tree_memory(&child, system));
        std::thread::sleep(SAMPLE);
    };
    if !status.success() {
        return Err(format!("{command:?} failed with {status}").into());
    }
    Ok(most / 1_000_000)
}

fn tree_memory(root: &Child, system: &mut System) -> u64 {
    system.refresh_processes_specifics(
        ProcessesToUpdate::All,
        true,
        // On Linux, a task is a thread, and each would count as a process.
        ProcessRefreshKind::nothing().with_memory().without_tasks(),
    );
    let root = Pid::from_u32(root.id());
    let belongs = |mut pid: Pid| {
        // Every process has few ancestors; the limit is for loops of reused ids.
        for _ in 0..16 {
            if pid == root {
                return true;
            }
            match system.process(pid).and_then(|process| process.parent()) {
                Some(parent) => pid = parent,
                None => return false,
            }
        }
        false
    };
    system
        .processes()
        .iter()
        .filter(|(pid, _)| belongs(**pid))
        // On Windows this is the memory that a process shares with nobody, so the sum counts
        // nothing twice. Elsewhere it would be the address space, which says little.
        .map(|(_, process)| match cfg!(windows) {
            true => process.virtual_memory(),
            false => process.memory(),
        })
        .sum()
}

fn median_of(runs: usize, mut measure: impl FnMut() -> Result<f64>) -> Result<f64> {
    // The first run only fills the caches.
    measure()?;
    let times = (0..runs).map(|_| measure()).collect::<Result<Vec<_>>>()?;
    Ok(median(&times))
}

fn median(times: &[f64]) -> f64 {
    let mut sorted = times.to_vec();
    sorted.sort_by(f64::total_cmp);
    let middle = sorted.len() / 2;
    if sorted.len() % 2 == 1 {
        sorted[middle]
    } else {
        (sorted[middle - 1] + sorted[middle]) / 2.0
    }
}

/// `npm` and its like are scripts on Windows, which only start with their full name.
fn program(name: &str) -> Command {
    if cfg!(windows) {
        Command::new(format!("{name}.cmd"))
    } else {
        Command::new(name)
    }
}

fn target_folder(root: &Path) -> Result<PathBuf> {
    let metadata = output(
        Command::new(env!("CARGO"))
            .args(["metadata", "--format-version=1", "--no-deps"])
            .current_dir(root),
    )?;
    let metadata: Value = serde_json::from_str(&metadata)?;
    let folder = metadata["target_directory"].as_str();
    Ok(folder.ok_or("cargo names its target folder")?.into())
}

/// Today's date (UTC), such as 2026-12-24.
fn today() -> String {
    let seconds = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |time| time.as_secs());
    let (year, month, day) = date(seconds / 86_400);
    format!("{year}-{month:02}-{day:02}")
}

/// The date that is `days` after 1970-01-01.
fn date(mut days: u64) -> (u64, u64, u64) {
    let leap = |year: u64| {
        year.is_multiple_of(4) && (!year.is_multiple_of(100) || year.is_multiple_of(400))
    };
    let mut year = 1970;
    while days >= 365 + u64::from(leap(year)) {
        days -= 365 + u64::from(leap(year));
        year += 1;
    }
    let february = 28 + u64::from(leap(year));
    let mut month = 1;
    for length in [31, february, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31] {
        if days < length {
            break;
        }
        days -= length;
        month += 1;
    }
    (year, month, days + 1)
}

/// The results as a page for people.
fn report(results: &Value, base: &str) -> String {
    let (machine, versions) = (&results["machine"], &results["versions"]);
    let text = |value: &Value| value.as_str().unwrap_or("unknown").to_string();
    let seconds = |value: &Value| format!("{:.2} s", value.as_f64().unwrap_or(f64::NAN));
    let mut page = format!(
        "# Benchmark, {}\n\n\
         {} with {} threads, {} GB of memory, {}, {}.\n\n\
         Every video has 300 frames of 1920×1080 at 30 fps, encoded by x264 with CRF 18 and the \
         preset medium. Times are medians of {} runs, from the start of the command to the \
         finished file. What was measured and how: [bench/README.md](../README.md). All exports: \
         [{base}.json]({base}.json).\n",
        text(&results["date"]),
        text(&machine["cpu"]),
        machine["threads"],
        machine["memory_gb"],
        text(&machine["gpu"]),
        text(&machine["os"]),
        results["runs"],
    );
    for scene in results["scenes"].as_array().into_iter().flatten() {
        let name = text(&scene["scene"]);
        let (remotion, cpu, gpu) = (
            &scene["remotion"],
            &scene["oxmotion"],
            &scene["oxmotion_gpu"],
        );
        let row = |what: &str, key: &str| {
            let cells = [remotion, cpu, gpu].map(|tool| seconds(&tool[key]));
            format!("| {what} | {} |\n", cells.join(" | "))
        };
        let times = |tool: &Value| {
            let ratio = remotion["export"].as_f64().unwrap_or(f64::NAN)
                / tool["export"].as_f64().unwrap_or(f64::NAN);
            format!("**{ratio:.1}×**")
        };
        page += &format!(
            "\n## {name}\n\n\
             | | Remotion | oxmotion | oxmotion `--gpu` |\n|---|---|---|---|\n\
             {}| Speed, with Remotion as 1× | 1× | {} | {} |\n\
             | Drawing alone, without encoding | | {} | {} |\n{}\
             | Most memory used | {} MB | {} MB | {} MB |\n\n\
             x264 alone needs {} for these frames. Of the settings that were tried, Remotion was \
             fastest with `--concurrency={}`{}.\n\n\
             ![Frames {} of both videos: oxmotion on the left, Remotion on the right]({base}-{name}.jpg)\n",
            row("Export", "export"),
            times(cpu),
            times(gpu),
            seconds(&cpu["drawing"]),
            seconds(&gpu["drawing"]),
            row(&format!("Frame {STILL} as a PNG"), "still"),
            remotion["memory_mb"],
            cpu["memory_mb"],
            gpu["memory_mb"],
            seconds(&scene["encoding"]),
            remotion["concurrency"],
            remotion["gl"]
                .as_str()
                .map(|gl| format!(" and `--gl={gl}`"))
                .unwrap_or_default(),
            SHOWN.map(|frame| frame.to_string()).join(", "),
        );
    }
    let bundling = &results["bundling"];
    page += &format!(
        "\n## Not in these times\n\n\
         Before it renders, Remotion bundles a project: {} the first time and {} after that. \
         oxmotion's times include everything it does.\n\n\
         ## Versions\n\n\
         - oxmotion {}, with {}\n\
         - Remotion {}, with {}, Chrome Headless Shell {} and Node.js {}\n",
        seconds(&bundling["first"]),
        seconds(&bundling["again"]),
        text(&versions["oxmotion"]),
        text(&versions["ffmpeg"]),
        text(&versions["remotion"]),
        text(&versions["remotion_ffmpeg"]),
        text(&versions["remotion_chrome"]),
        text(&versions["node"]),
    );
    page
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_are_right() {
        assert_eq!(date(0), (1970, 1, 1));
        assert_eq!(date(59), (1970, 3, 1));
        // 2000 was a leap year, though it is divisible by 100.
        assert_eq!(date(11_016), (2000, 2, 29));
        assert_eq!(date(20_810), (2026, 12, 23));
    }

    #[test]
    fn medians_are_right() {
        assert_eq!(median(&[3.0, 1.0, 2.0]), 2.0);
        assert_eq!(median(&[4.0, 1.0, 2.0, 3.0]), 2.5);
    }
}

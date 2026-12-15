"""Instrument only throwaway source archives. Preserve the UI and all workload phases."""
from hashlib import sha256
from pathlib import Path
import shutil
import subprocess
import sys

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent))
import build
from instrument import replace_once

BASE = "bde25e83a54efc79c072d79285fa944c8d84f2285e8d11d612a6386f70043b3c"
PATCH = "f8d86a709837ac080c70f6c57e3a303ed3ab22e187aa322646c9e2722c5e4068"
PROPOSAL = "c4703155ceb843101a239aa3a2c55659fe2463b9186ba9a72a27601d38709166"
TIMER = "d084698d83df2e8352b50dc7f2003e2891cda80ffd376ef73134560fd29e21d1"
VARIANTS = ("before", "after")


def digest(path):
    return sha256(path.read_bytes()).hexdigest()


def verify(path, expected):
    if path.is_symlink() or digest(path) != expected:
        raise ValueError("Unexpected source: " + path.name)


def prepare(tree, variant):
    if (variant not in VARIANTS or not (tree.parent / ".benchmark-scratch").is_file()
            or (tree / ".git").exists() or tree.is_symlink()):
        raise ValueError("Expected a disposable source archive and a known variant")
    pacing = tree / "src/pacing.rs"
    verify(pacing, BASE)
    timer = tree / "src/pacing/one_shot.rs"
    source = {"src/pacing.rs": BASE}
    if variant == "after":
        patch = HERE / "candidate/pacing.patch"
        alternate = HERE / "candidate/pacing/one_shot.rs"
        verify(patch, PATCH)
        verify(alternate, TIMER)
        timer.parent.mkdir()
        subprocess.run(["git", "apply", "--whitespace=error", "--include=src/pacing.rs", patch],
                       cwd=tree, check=True)
        shutil.copyfile(alternate, timer)
        verify(pacing, PROPOSAL)
        verify(timer, TIMER)
        source = {"src/pacing.rs": PROPOSAL, "src/pacing/one_shot.rs": TIMER}
        # Diagnostic only: this distinguishes a native wake from the sleep fallback.
        timer.write_text(timer.read_text() + """
impl Clock {
    pub(super) fn queue_ready(&self) -> bool { self.0.is_some() }
}
""")
    body = replace_once(pacing.read_text(), "budget: Budget,\n    ) {",
                        "budget: Budget,\n    ) -> (f64, f64, bool) {")
    body = replace_once(body, "*self = Self::default();\n            return;",
                        "*self = Self::default();\n            return (0., 0., false);")
    queue = "false"
    if variant == "after":
        queue = """{
            #[cfg(target_os = "macos")]
            { !wait.is_zero() && self.clock.queue_ready() }
            #[cfg(not(target_os = "macos"))]
            { false }
        }"""
    end = "        }\n    }\n\n    ///"
    before, anchor, after = body.partition(end)
    if not anchor or "if !wait.is_zero()" not in before:
        raise ValueError("Unexpected pacer implementation")
    pacing.write_text(before + """        }
        (wait.as_secs_f64() * 1_000., now.elapsed().as_secs_f64() * 1_000., """ + queue +
                      ")\n    }\n\n    ///" + after)

    entry = tree / "src/entrypoint.rs"
    text = replace_once(entry.read_text(), "self.pacer.prepare(", "let sample = self.pacer.prepare(")
    entry.write_text(replace_once(text, "crate::workload::drive(",
        "crate::workload::note_wait(sample, raw_input, &self.app);\n        crate::workload::drive("))
    app = tree / "src/app.rs"
    anchor = """fn sync_power(&mut self, ctx: &egui::Context) {
        let conditions = self.power.conditions();"""
    app.write_text(replace_once(app.read_text(), anchor, """fn sync_power(&mut self, ctx: &egui::Context) {
        static SIMULATE: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        let mut conditions = self.power.conditions();
        let simulated = SIMULATE.get_or_init(|| {
            let path = std::path::PathBuf::from(std::env::var_os("MOTION_UI_TRACE").unwrap());
            path.parent().and_then(std::path::Path::file_name) == Some(std::ffi::OsStr::new("saver"))
        });
        if *simulated {
            conditions.saver = true;
        }"""))
    workload = tree / "src/workload.rs"
    text = replace_once(workload.read_text(), "    frames: Vec<",
                        "    waits: Vec<[f64; 8]>,\n    frames: Vec<")
    text = replace_once(text, "            frames: Vec::with_capacity(",
                        "            waits: Vec::with_capacity(MAX_FRAMES),\n"
                        "            frames: Vec::with_capacity(")
    text = replace_once(text, '"frames":self.frames', '''"frames":self.frames,
            "transition_assertions":true,
            "wait_columns":["t_s","requested_ms","elapsed_ms","queue_ready",
                            "focused","screen_hz","setting","saver"],
            "waits":self.waits''')
    workload.write_text(text + "\n" + (HERE / "probes.rs").read_text())
    return source


def archive(repo, destination, variant):
    destination.mkdir()
    (destination / ".benchmark-scratch").touch()
    tree = destination / "source"
    build.checked_source(repo, "motion", tree)
    build.normalize_linker(tree, "motion", repo)
    return tree, prepare(tree, variant)

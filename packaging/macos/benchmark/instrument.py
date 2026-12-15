"""Apply identical UI instrumentation to temporary source archives only."""
import argparse
import hashlib
import shutil
from pathlib import Path

HERE = Path(__file__).resolve().parent
LOCK = {
    "stock": "981af3045fce97f2f435c5f51260b76fb593188bc202e16d04b2c6acdc5212ef",
    "motion": "3916cdad452fc34998af0e449288266fd49f4cea04d4558afc6c5e66aed02893",
}


def replace_once(source, before, after):
    if source.count(before) != 1:
        raise ValueError(f"Expected exactly one instrumentation anchor: {before}")
    return source.replace(before, after)


def instrument(tree, arm):
    tree = tree.resolve()
    if (tree / ".git").exists() or not (tree.parent / ".benchmark-scratch").is_file():
        raise RuntimeError("Only disposable benchmark source archives may be instrumented")
    if hashlib.sha256((tree / "Cargo.lock").read_bytes()).hexdigest() != LOCK[arm]:
        raise ValueError("Unexpected lockfile, refusing to change the source")
    binary = tree / "src/spotifast.rs"
    entry = tree / "src/entrypoint.rs"
    images = tree / "src/images.rs"
    launcher = replace_once(binary.read_text(), "mod entrypoint;", "mod entrypoint;\nmod workload;")
    launcher = replace_once(launcher, "    entrypoint::run()", """    if std::env::args_os().nth(1).as_deref() != Some(std::ffi::OsStr::new("--demo"))
        || std::env::var_os("MOTION_UI_TRACE").is_none()
    {
        eprintln!("Offline benchmark only");
        std::process::exit(2);
    }
    entrypoint::run()""")
    source = replace_once(
        entry.read_text(),
        "if cli.demo_shot.is_some() {\n        options = app::AppOptions",
        "if demo {\n        options = app::AppOptions",
    )
    apply = "spotifast::demo::apply_flags(&mut app, cli.demo_page.as_deref(), cli.demo_show.as_deref());"
    extra = """
        app.show_friends_panel = false;
        app.settings.sidebar_visible = true;
        app.settings.check_for_updates = false;
        app.settings.update_automatically = false;
        if let Some(remote) = app.remote.as_mut() { remote.state.is_playing = false; }
    """
    if arm == "motion":
        extra += """
        app.settings.global_fps = std::env::var("MOTION_BENCH_CAP").unwrap().parse().unwrap();
        """
        adapter = "let info = state.adapter.get_info();"
        source = replace_once(
            source, adapter,
            adapter + '\n                crate::workload::graphics(&format!("{:?}", info.backend), &info.name);',
        )
    else:
        # v0.18.0 has no offline fixture cache-miss guard. Do not allow a CDN fallback.
        anchor = "let discarded = self.discarded(url);\n                let mut response = self"
        artwork = replace_once(images.read_text(), anchor, '''let discarded = self.discarded(url);
                if url.starts_with("https://picsum.photos/seed/spotifast") {
                    return Err("missing offline demo artwork".into());
                }
                let mut response = self''')
    source = replace_once(source, apply, apply + extra)
    gl = 'log::info!(\n                        "OpenGL renderer: {}; vendor: {}; version: {}",'
    source = replace_once(
        source, gl,
        'crate::workload::graphics("OpenGL", &gl.get_parameter_string(eframe::glow::RENDERER));\n                    ' + gl,
    )
    anchor = "if let Some(drag) = self.drag.as_mut() {"
    source = replace_once(source, anchor, "crate::workload::drive(&mut self.app, _ctx, raw_input);\n        " + anchor)
    source = replace_once(source, "app.frame_ui(ui);", """let started = std::time::Instant::now();
        app.frame_ui(ui);
        crate::workload::record(app, ui.ctx(), started);""")
    if arm == "stock":
        images.write_text(artwork)
    binary.write_text(launcher)
    entry.write_text(source)
    shutil.copyfile(HERE / "workload.rs", tree / "src/workload.rs")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("arm", choices=LOCK)
    parser.add_argument("tree", type=Path)
    args = parser.parse_args()
    instrument(args.tree, args.arm)

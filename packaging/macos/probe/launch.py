"""Run the exact mounted distribution on a fresh hosted macOS runner only."""
import os
import subprocess
import sys
import tempfile
from pathlib import Path

from smoke import offline_env


def launch(binary, check_window):
    if (os.environ.get("GITHUB_ACTIONS") != "true"
            or os.environ.get("RUNNER_ENVIRONMENT") != "github-hosted"
            or os.environ.get("RUNNER_OS") != "macOS"):
        raise RuntimeError("A disposable GitHub-hosted Mac is required")
    with tempfile.TemporaryDirectory(prefix="motion-launch-") as home:
        env = dict(offline_env(), HOME=home)
        helper = subprocess.run(
            [binary, "--apply-update", str(Path(home) / "missing-job.json")],
            env=env, capture_output=True, timeout=15, check=False,
        )
        if helper.returncode != 1 or not helper.stderr:
            raise RuntimeError("Invalid update job did not reach the helper error handler")
        print("Missing update job rejected cleanly", flush=True)

        # Fresh runner: no credentials, prompts answered, or playback requested.
        app = subprocess.Popen([binary], env=env)
        try:
            subprocess.run([check_window, str(app.pid)], check=True, timeout=40)
            for _ in range(2):
                reply = subprocess.run(
                    [binary, "now-playing", "--raw"], env=env, capture_output=True,
                    timeout=10, check=True,
                )
                if not reply.stdout.strip() or app.poll() is not None:
                    raise RuntimeError("No reply from the mounted app")
            print("Mounted app responds to read-only playback status requests", flush=True)
        finally:
            if app.poll() is None:
                app.terminate()
                try:
                    app.wait(timeout=15)
                except subprocess.TimeoutExpired:
                    app.kill()
                    app.wait()
                    raise
        if app.returncode != 0:
            raise RuntimeError(f"Release app exited with status {app.returncode}")
        print("Clean app shutdown", flush=True)


if __name__ == "__main__":
    launch(*sys.argv[1:])

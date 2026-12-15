"""Hosted-only negative smoke test for the display observer."""

import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile


def main(clock):
    env = os.environ
    if (sys.platform != "darwin" or env.get("GITHUB_ACTIONS") != "true"
            or env.get("RUNNER_ENVIRONMENT") != "github-hosted"
            or env.get("RUNNER_OS") != "macOS"):
        raise RuntimeError("A disposable GitHub-hosted Mac is required")

    with tempfile.TemporaryDirectory(prefix="spotifast-display-smoke-") as directory:
        output = Path(directory) / "no-window.json"
        # This process has no window. The observer must not substitute any other
        # window in the guest, and must stop when this exact process exits.
        with subprocess.Popen(["/bin/sleep", "0.75"]) as target:
            with subprocess.Popen([clock, str(target.pid), str(output)]) as observer:
                try:
                    target.wait(timeout=5)
                    if observer.wait(timeout=10) != 0:
                        raise RuntimeError("The display observer failed")
                finally:
                    if target.poll() is None:
                        target.kill()
                    if observer.poll() is None:
                        observer.kill()
            data = json.loads(output.read_text(encoding="utf-8"))
            if not (data["schema_version"] == 1
                    and data["app_pid"] == target.pid
                    and data["status"] == "no_onscreen_app_window"
                    and data["stop_reason"] == "app_exited"
                    and data["window"] is None
                    and data["display"] is None
                    and data["host"]["virtualized"] is True
                    and data["clock"]["status"] == "display_unavailable"
                    and data["clock"]["samples"] == []
                    and data["clock"]["measures_app_presentations"] is False):
                raise RuntimeError("Windowless target was not distinguished")
    print("Display observer stopped and reported no window for the exact test PID")


if __name__ == "__main__":
    main(sys.argv[1])

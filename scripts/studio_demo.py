"""Run Studio against a temporary paused engine with SDK access disabled."""

import os
import subprocess
import tempfile
import time


def main():
    # Keep socket paths short even on macOS. Never share a user's leases or settings.
    with tempfile.TemporaryDirectory(prefix="ug-studio-", dir="/tmp") as state:
        env = dict(os.environ, WOOTING_STATE_DIR=state, WOOTING_DEV_SIMULATION="1")
        env.pop("WOOTING_DEV_SUPERVISED", None)
        cli = "target/debug/underglow"
        with subprocess.Popen(
            [cli, "engine", "--paused", "--config", "examples/layers-profile.toml"],
            env=env,
        ) as engine:
            try:
                deadline = time.monotonic() + 10
                while not os.path.exists(os.path.join(state, "control.sock")):
                    if engine.poll() is not None or time.monotonic() >= deadline:
                        raise SystemExit("Demo engine did not start")
                    time.sleep(0.05)
                # Use the same v3 document as the private Studio preview.
                with open("examples/cpu-memory.json", "rb") as fixture:
                    subprocess.run(
                        [cli, "control", "setup", "replace", "--expected-revision", "0"],
                        stdin=fixture, stdout=subprocess.DEVNULL, env=env, check=True,
                    )
                print(f"Demo CLI: WOOTING_STATE_DIR={state} {cli} control studio-info", flush=True)
                subprocess.run(["studio/src-tauri/target/debug/underglow-studio"], env=env, check=True)
            finally:
                engine.terminate()
                try:
                    engine.wait(timeout=5)
                except subprocess.TimeoutExpired:
                    engine.kill()


if __name__ == "__main__":
    try:
        main()
    except KeyboardInterrupt:
        pass

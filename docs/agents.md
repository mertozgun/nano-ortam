# Test two fixes in parallel

Two agents propose fixes for a word counter. Both handle `one two`. Only one gets the right answer when there are three spaces between the words.

This Python script gives each fix a copy of the same project, runs the tests in parallel and keeps the passing copy so you can open it yourself.

The script calls the [Ortam CLI](commands.md) and includes both patches, so you can run it without a model key. You’ll need the Ortam v0.19.0 candidate on the host and runners, Python 3 on the host and three unused sandbox names (`project`, `spaces` and `words`).

## Prepare the project once

The counter must handle repeated spaces and empty input. Put the tests in a computer called `project`. Suspend it so you can reuse the starting point.

```sh
ortam up project --new --json
ortam write project test_words.py <<'PY'
from words import count

for text, expected in [("one two", 2), ("one   two", 2), ("", 0)]:
    if count(text) != expected:
        raise SystemExit(42)
PY
ortam suspend project
```

![The suspended project feeds two independent tests. The spaces fix fails. The words fix passes and stays available for review.](figures/agents.svg)

## Run both candidates

Run this on the **host**. The script sends each patch to its own sandbox. It deletes a sandbox only when the test returns `42`. Other errors leave the sandbox available for inspection.

```python
import json
import subprocess
from concurrent.futures import ThreadPoolExecutor

patches = {
    "spaces": 'def count(s): return len(s.split(" "))',
    "words": 'def count(s): return len(s.split())',
}

def ortam(*args, source=""):
    return subprocess.check_output(
        ["ortam", *args], input=source, text=True
    )

def test(line):
    info = json.loads(line)
    name = info["name"]
    target = name + "@" + info["id"]
    ortam("write", target, "words.py", source=patches[name])
    result = subprocess.run(
        ["ortam", "exec", target, "--", "python3", "test_words.py"],
        stdin=subprocess.DEVNULL,
    )
    if result.returncode == 0:
        print(name, "passed")
    elif result.returncode == 42:
        print(name, "failed")
        ortam("delete", target)
    else:
        result.check_returncode()

receipts = ortam("fork", "project", *patches, "--json")
with ThreadPoolExecutor(max_workers=2) as pool:
    list(pool.map(test, receipts.splitlines()))
```

Expect both lines, in either order.

```text
spaces failed
words passed
```

The `spaces` fix counts empty strings between spaces. The `words` fix ignores them. [Open a shell](access.md) with `ortam exec words` to look around, or read the file and suspend the sandbox for review.

```sh
ortam read words words.py
ortam suspend words
```

When you finish, delete the two remaining computers with `ortam delete words project`.

## Handle an interrupted request

- Give each attempt a unique name. Keep each JSON line from `up --json` or `fork --json`, including any lines emitted before an error. Use `name@id` so an old request can't affect a new computer with the same name.
- A failed `fork` can leave some children running. Use [inspect](commands.md#inspect-a-computer) with each returned `name@id` before you try again. A name alone cannot tell you whether the computer belongs to your request. A lost reply can hide a completed command.
- Keep a [log and a result file](access.md#leave-a-job-running) for long tasks. Check external effects separately. Rolling back a disk can't undo a push or an API request.

The example trusts both patches. A guest with sudo can change its own tests. Evaluate untrusted submissions outside the guest and keep unrelated customers on separate infrastructure.

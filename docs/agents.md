# Test two fixes in parallel

Give each agent its own copy of a prepared computer. Your app chooses the patches and checks the results. Ortam supplies the Linux processes, files, and exit codes.

This example takes two proposed fixes for a word counter. It runs both against the same tests and leaves the passing computer ready for a human to inspect. You need [Ortam](install.md), Python 3 on the host, and three unused names.

## Prepare the project once

The counter must handle repeated spaces and empty input. Put the tests in a computer called `project`. Suspend it so you can reuse the starting point.

```sh
ortam up project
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

Run this Python on the **host**. The two strings stand in for code returned by your agents. Send source on standard input. Only the test’s specific failure code (`42`) triggers cleanup.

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

def test(name):
    info = json.loads(ortam("inspect", name))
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

ortam("fork", "project", *patches)
with ThreadPoolExecutor(max_workers=2) as pool:
    list(pool.map(test, patches))
```

Expect both lines, in either order.

```text
spaces failed
words passed
```

The second fix treats a run of spaces as one separator. Join `words` with `ortam exec words` or read the result. Suspend it for review.

```sh
ortam read words words.py
ortam suspend words
```

When you finish, delete the two remaining computers with `ortam delete words project`.

## Handle an interrupted request

- Give each attempt a unique name. Persist the `id` from [inspect](commands.md#inspect-a-computer) as soon as the computer exists. Use `name@id` so an old request can't affect a new computer with the same name.
- A failed `fork` can leave some children running. Inspect each intended name before you try again. A lost reply can hide a completed command.
- Keep a [log and a result file](access.md#leave-a-job-running) for long tasks. Check external effects separately. Rolling back a disk can't undo a push or an API request.

The example trusts both patches. A guest with sudo can change its own tests. Evaluate untrusted submissions outside the guest and keep unrelated customers on separate infrastructure.

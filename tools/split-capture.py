#!/usr/bin/env python3
"""Split the text stream from capture-fixture.sh into a tree of files.

    python tools/split-capture.py capture.txt fixtures/my-machine

The stream comes from another machine, so it is treated as untrusted: every path
must stay inside the target directory, and anything else is refused.
"""

import sys
from pathlib import Path, PurePosixPath


# Linux file names may hold characters that Windows cannot store (the powercap
# directories are called "intel-rapl:0"). So that one fixture tree works on every
# platform, those characters are percent-encoded: "intel-rapl:0" is stored as
# "intel-rapl%3A0". A reader of a fixture tree decodes them again.
ENCODE = '%<>:"|?*'


def encode(part: str) -> str:
    return "".join(f"%{ord(c):02X}" if c in ENCODE else c for c in part)


def safe(target: Path, name: str) -> Path:
    path = PurePosixPath(name)
    if path.is_absolute():
        path = PurePosixPath(*path.parts[1:])
    if not path.parts or ".." in path.parts or "." in path.parts or any("\\" in p for p in path.parts):
        raise ValueError(f"refusing path {name!r}")
    out = (target / Path(*[encode(p) for p in path.parts])).resolve()
    if target.resolve() not in out.parents:
        raise ValueError(f"refusing path {name!r}")
    return out


def split(text: str, target: Path) -> int:
    target.mkdir(parents=True, exist_ok=True)
    written, name, lines, done = 0, None, [], False
    for line in text.splitlines():
        if line.startswith("@@FILE "):
            name, lines = line[len("@@FILE "):], []
        elif line == "@@END" and name is not None:
            out = safe(target, name)
            out.parent.mkdir(parents=True, exist_ok=True)
            body = "\n".join(lines).rstrip("\n")
            out.write_text(body + "\n", encoding="utf-8", newline="\n")
            written += 1
            name = None
        elif line == "@@DONE":
            done = True
        elif name is not None:
            lines.append(line)
    if not done:
        raise ValueError("the capture is incomplete: it has no @@DONE line")
    return written


def main() -> int:
    if len(sys.argv) != 3:
        print(__doc__)
        return 2
    count = split(Path(sys.argv[1]).read_text(encoding="utf-8", errors="replace"), Path(sys.argv[2]))
    print(f"wrote {count} files to {sys.argv[2]}")
    return 0


if __name__ == "__main__":
    sys.exit(main())

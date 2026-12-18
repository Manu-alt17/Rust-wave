#!/usr/bin/env python3
"""Find functions that LLVM's Xtensa backend miscompiles.

A function whose locals need more alignment than the stack gives (64 bytes,
for the cache-padded state of a std channel) realigns the stack pointer in
its prologue: `entry a1, N`, then `and`/`sub`/`add.n a1, ...`. If it also
takes arguments on the stack (more than the six argument registers, the
hidden pointer for a large return value included), it reads them at
`a1 + N + k` from the realigned pointer, up to 64 bytes away from where the
caller put them. 1.6.0-beta.2 to beta.4 aborted at every boot because of it
(see `ServiceSetup` in src/remote_library/service.rs).

Usage: check_stack_realign_args.py OBJDUMP_OUTPUT
where the input is `llvm-objdump -d --mcpu=esp32s3 --no-show-raw-insn ELF`
from Espressif's esp-clang, on a build with symbols
(`CARGO_PROFILE_RELEASE_STRIP=false`): a stripped one has no function
names to go by, and is refused. Prints the functions found; exits 1 if any.
"""
import re
import sys

ENTRY = re.compile(r"\tentry\ta1, (\d+)")
REALIGN = re.compile(r"\tand\ta\d+, a1, a\d+")
LOAD = re.compile(r"\tl32i(?:\.n)?\ta\d+, a1, (\d+)")
LABEL = re.compile(r"^[0-9a-f]+ <(.+)>:")


def main(path):
    found = {}
    functions = 0
    name = frame = None
    realigned = False
    seen = 0
    with open(path, encoding="utf-8", errors="replace") as listing:
        for line in listing:
            label = LABEL.match(line)
            if label:
                name, frame, realigned, seen = label.group(1), None, False, 0
                functions += 1
                continue
            if name is None:
                continue
            seen += 1
            entry = ENTRY.search(line)
            if entry and frame is None:
                frame = int(entry.group(1))
                continue
            if frame is not None and seen < 8 and REALIGN.search(line):
                realigned = True
            if realigned:
                load = LOAD.search(line)
                if load and int(load.group(1)) >= frame:
                    found.setdefault(name, set()).add(int(load.group(1)))
    if functions < 1000:
        print(f"only {functions} functions in the listing: build without stripping")
        return 2
    for name, offsets in sorted(found.items()):
        print(f"stack-args-after-realign offsets={sorted(offsets)} {name}")
    return 1 if found else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1]))

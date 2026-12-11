#!/usr/bin/env python3
"""Checks a built Windows executable and prints what it is: python3 check-exe.py <exe>, with LLVM_MINGW set.

Fails unless the executable is a GUI program for ARM64 or x64 (no console window), carries its manifest, icon and
version information (ruling W6), is named what its version information says (`OriginalFilename`, from
sorello-win-shell's identity), has no debug sections (ruling B5), and imports no DLL that would have to ship beside
it: no `lib*.dll` from the toolchain, no Visual C++ runtime. Every other import is printed for a reader to judge; a
Mac cannot tell a Windows system DLL from any other.
"""
import os
import re
import subprocess
import sys

MACHINES = {"IMAGE_FILE_MACHINE_ARM64": "ARM64", "IMAGE_FILE_MACHINE_AMD64": "x64"}
NEEDED_RESOURCES = ("MANIFEST", "GROUP_ICON", "ICON", "VERSIONINFO")
SHIPPED_BESIDE = re.compile(r"^(lib.*|vcruntime.*|msvcp.*|concrt.*)\.dll$", re.IGNORECASE)


def tool(name, *args):
    mingw = os.environ.get("LLVM_MINGW", "")
    if not mingw:
        raise SystemExit("check-exe: LLVM_MINGW is not set")
    result = subprocess.run([os.path.join(mingw, "bin", name), *args], capture_output=True, text=True)
    if result.returncode != 0:
        raise SystemExit("check-exe: %s failed: %s" % (name, result.stderr.strip()))
    return result.stdout


class Damaged(Exception):
    """The version information cannot be read as Microsoft's `String` structure says it is laid out."""


def version_string(data, key):
    """A value from the version information's string table, found in the file's bytes as UTF-16, or None when the
    key is not there. The entry is Microsoft's `String` structure (`wLength`, `wValueLength`, `wType`, the key, then
    the value), so the value is read only up to the entry's own `wLength`: a damaged or cut file raises `Damaged`
    and never reads past it."""
    needle = key.encode("utf-16-le") + b"\x00\x00"
    at = data.find(needle)
    while at >= 0 and at % 2:
        at = data.find(needle, at + 1)
    if at < 0:
        return None
    start = at - 6
    if start < 0:
        raise Damaged("%s has no entry header before it" % key)
    length = int.from_bytes(data[start:start + 2], "little")
    end = start + length
    if length < 6 + len(needle) or end > len(data):
        raise Damaged("%s's entry says it is %d bytes, which the file does not hold" % (key, length))
    value = data[at + len(needle):end]
    if len(value) % 2:
        value = value[:-1]
    try:
        text = value.decode("utf-16-le")
    except UnicodeDecodeError:
        raise Damaged("%s's value is not UTF-16" % key) from None
    # Padding NULs come before the value; the value ends with its own NUL inside the entry.
    text = text.lstrip("\x00")
    if "\x00" not in text:
        raise Damaged("%s's value does not end inside its entry" % key)
    return text.split("\x00")[0]


def main():
    path = sys.argv[1]
    problems = []
    headers = tool("llvm-readobj", "--file-headers", path)
    machine = re.search(r"Machine: (\w+)", headers).group(1)
    subsystem = re.search(r"Subsystem: (\w+)", headers).group(1)
    resources = re.findall(r"^  Type: (\w+)", tool("llvm-readobj", "--coff-resources", path), re.MULTILINE)
    imports = re.findall(r"DLL Name: (\S+)", tool("llvm-objdump", "-p", path))
    sections = re.findall(r"^\s*\d+\s+(\S+)", tool("llvm-objdump", "-h", path), re.MULTILINE)
    with open(path, "rb") as handle:
        data = handle.read()
    def string(key):
        try:
            return version_string(data, key)
        except Damaged as damage:
            problems.append("its version information is damaged: %s" % damage)
            return None

    original = string("OriginalFilename")

    if machine not in MACHINES:
        problems.append("machine %s is neither ARM64 nor x64" % machine)
    if subsystem != "IMAGE_SUBSYSTEM_WINDOWS_GUI":
        problems.append("subsystem %s, not the GUI subsystem" % subsystem)
    for needed in NEEDED_RESOURCES:
        if needed not in resources:
            problems.append("no %s resource" % needed)
    if original != os.path.basename(path):
        problems.append("its version information names it %r" % original)
    debug = [name for name in sections if name.startswith(".debug")]
    if debug:
        problems.append("debug sections %s" % ", ".join(debug))
    beside = [name for name in imports if SHIPPED_BESIDE.match(name)]
    if beside:
        problems.append("imports %s, which would have to ship beside it" % ", ".join(beside))

    print("%s: %s, %s, %.1f MB" % (path, MACHINES.get(machine, machine), subsystem, len(data) / 1e6))
    print("  resources: %s" % ", ".join(resources))
    print("  OriginalFilename: %s, FileDescription: %s, FileVersion: %s" % (
        original, string("FileDescription"), string("FileVersion")))
    print("  imports: %s" % ", ".join(sorted(set(imports), key=str.lower)))
    for problem in problems:
        print("check-exe: %s: %s" % (path, problem), file=sys.stderr)
    return 1 if problems else 0


if __name__ == "__main__":
    sys.exit(main())

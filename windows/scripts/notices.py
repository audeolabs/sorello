#!/usr/bin/env python3
"""Writes windows/ThirdPartyNotices.md, the notices the Windows executable ships with, or checks it is current.

    python3 -I scripts/notices.py           write it (make notices)
    python3 -I scripts/notices.py --check   fail if it differs from what would be written (make check)

Run from windows/ with LLVM_MINGW set (README.md, "Setting up"). It reads only what is on the machine: the crates the
executable is built from, as `cargo metadata` resolves them for both Windows targets (Cargo's fetched sources hold
their licence files), the toolchain's own notices, and the repository's. Nothing is downloaded. Python 3.9 or later.

What it covers:
- every outside crate the `sorello` executable reaches through normal dependencies, with each licence file the crate
  ships (or, for a crate that ships none, the standard text of each licence it declares, from the Rust toolchain);
- the Rust standard library, whose own notices file is too large to repeat and is copied beside the executable;
- the runtime llvm-mingw links into the executable: the mingw-w64 runtime and LLVM's libunwind;
- Rune's own notices and the licences of the fonts in Rune's assets, when Rune is in the executable;
- Urbanist's licence, when the UI is in the executable (ruling U9);
- the speech model's notices, as its publisher ships them at the pinned revision (`Models/notices/`), since the
  app downloads the model. They must be the pinned revision's: the check fails when the pin moves without them.
"""
import hashlib
import json
import os
import re
import subprocess
import sys

WINDOWS = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
REPOSITORY = os.path.dirname(WINDOWS)
OUTPUT = os.path.join(WINDOWS, "ThirdPartyNotices.md")
TARGETS = ("aarch64-pc-windows-gnullvm", "x86_64-pc-windows-gnullvm")
EXECUTABLE = "sorello"
LICENCE_FILE = re.compile(r"^(licen[cs]e|copying|notice|copyright|unlicense)([-._].*)?$", re.IGNORECASE)
STD_NOTICES_NAME = "RustStandardLibraryNotices.html"
MODEL_PIN = os.path.join(WINDOWS, "Models", "model.lock.json")
MODEL_NOTICES = os.path.join(WINDOWS, "Models", "notices")


def run(command):
    result = subprocess.run(command, capture_output=True, text=True, cwd=WINDOWS)
    if result.returncode != 0:
        raise SystemExit("notices: %s failed:\n%s" % (" ".join(command), result.stderr))
    return result.stdout


def read(path):
    with open(path, encoding="utf-8", errors="replace") as handle:
        text = handle.read().replace("\r\n", "\n")
    return "\n".join(line.rstrip() for line in text.split("\n")).strip("\n") + "\n"


def model_pin():
    """The model's pin, after checking that `Models/notices/` holds the notices of the revision it names: they are
    copied by hand from the model's repository (NOTICE and LICENSE at its root), so a pin that moves without them
    would ship another revision's notices."""
    with open(MODEL_PIN, encoding="utf-8") as handle:
        pin = json.load(handle)
    noticed = read(os.path.join(MODEL_NOTICES, "REVISION")).strip()
    if noticed != pin["revision"]:
        raise SystemExit("notices: Models/notices/ holds the notices of revision %s, but Models/model.lock.json pins "
                         "%s: copy NOTICE and LICENSE from the pinned revision and update Models/notices/REVISION"
                         % (noticed, pin["revision"]))
    return pin


def shipped_packages():
    """{(name, version): package} for the outside crates the executable reaches on either Windows target, and the
    names of the workspace crates it reaches."""
    found, ours = {}, set()
    for target in TARGETS:
        metadata = json.loads(run(["cargo", "metadata", "--format-version", "1", "--offline", "--filter-platform",
                                   target]))
        packages = {package["id"]: package for package in metadata["packages"]}
        nodes = {node["id"]: node for node in metadata["resolve"]["nodes"]}
        roots = [p["id"] for p in packages.values() if p["name"] == EXECUTABLE and p["source"] is None]
        if len(roots) != 1:
            raise SystemExit("notices: the workspace has no package %r" % EXECUTABLE)
        seen, stack = set(roots), list(roots)
        while stack:
            for dependency in nodes[stack.pop()]["deps"]:
                if any(kind["kind"] is None for kind in dependency["dep_kinds"]) and dependency["pkg"] not in seen:
                    seen.add(dependency["pkg"])
                    stack.append(dependency["pkg"])
        for package_id in seen:
            package = packages[package_id]
            if package["source"] is not None:
                found[(package["name"], package["version"])] = package
            else:
                ours.add(package["name"])
    return found, ours


def licence_files(package):
    """The licence files a crate ships: those beside its Cargo.toml, else, for a crate from a git repository, the
    nearest ones above it in that checkout."""
    folder = os.path.dirname(package["manifest_path"])
    named = [package["license_file"]] if package.get("license_file") else []
    while True:
        files = sorted(name for name in os.listdir(folder)
                       if LICENCE_FILE.match(name) and os.path.isfile(os.path.join(folder, name)))
        files += [name for name in named if name not in files and os.path.isfile(os.path.join(folder, name))]
        if files or not package["source"].startswith("git+") or os.path.exists(os.path.join(folder, ".cargo-ok")):
            return [os.path.join(folder, name) for name in files]
        folder = os.path.dirname(folder)


def standard_texts(expression, sysroot, packages):
    """The standard text of each licence an SPDX expression names: the Rust toolchain's copy, or else the one licence
    file of a shipped crate that declares exactly that licence."""
    texts = []
    for identifier in sorted(set(re.findall(r"[A-Za-z0-9.+-]+", expression.replace("/", " OR ")))):
        if identifier in ("OR", "AND", "WITH"):
            continue
        path = os.path.join(sysroot, "share", "doc", "rust", "licenses", identifier + ".txt")
        if not os.path.isfile(path):
            donors = [files for key, files in ((key, licence_files(packages[key])) for key in sorted(packages))
                      if packages[key].get("license") == identifier and len(files) == 1]
            if not donors:
                raise SystemExit("notices: no licence file, and no standard text of %s for %r" % (identifier,
                                                                                                 expression))
            path = donors[0][0]
        texts.append(path)
    return texts


def toolchain_notices():
    mingw = os.environ.get("LLVM_MINGW", "")
    if not mingw:
        raise SystemExit("notices: LLVM_MINGW is not set; it names the llvm-mingw folder (README.md, \"Setting up\")")
    copies = [read(os.path.join(mingw, triple, "share", "mingw32", "COPYING.MinGW-w64-runtime.txt"))
              for triple in ("aarch64-w64-mingw32", "x86_64-w64-mingw32")]
    if copies[0] != copies[1]:
        raise SystemExit("notices: the two targets' mingw-w64 runtime notices differ")
    return copies[0], read(os.path.join(mingw, "LICENSE.TXT"))


def fence(text):
    """`text` as a code block, fenced with more backticks than any run inside it, so Markdown in it stays text."""
    ticks = "`" * max([3] + [len(run) + 1 for run in re.findall(r"`+", text)])
    return ticks + "text\n" + text + ticks + "\n"


def generate():
    sysroot = run(["rustc", "--print", "sysroot"]).strip()
    rustc = run(["rustc", "--version"]).split(" (")[0].strip()
    packages, ours = shipped_packages()
    texts, order, rows = {}, [], []
    for key in sorted(packages):
        package = packages[key]
        expression = package.get("license") or ""
        paths = licence_files(package)
        standard = not paths
        if standard:
            if not expression:
                raise SystemExit("notices: %s %s declares no licence and ships no licence file" % key)
            paths = standard_texts(expression, sysroot, packages)
        numbers = []
        for path in paths:
            text = read(path)
            digest = hashlib.sha256(text.encode()).hexdigest()
            if digest not in texts:
                texts[digest] = (len(order) + 1, text, [])
                order.append(digest)
            texts[digest][2].append("%s %s" % key)
            numbers.append(texts[digest][0])
        rows.append((key, expression or "see its licence file", numbers, standard))
    names = {name for name, _ in packages}
    mingw_runtime, llvm = toolchain_notices()

    out = ["# Third-party notices: Sorello for Windows", "",
           "Generated by `windows/scripts/notices.py` from what the Windows executable is built from; run "
           "`make -C windows notices` after a dependency changes. `make -C windows check` fails while this file "
           "is out of date.", "",
           "Sorello for Windows includes the software below. Each part keeps its own licence.", "",
           "1. [Rust crates](#rust-crates)",
           "2. [The Rust standard library](#the-rust-standard-library)",
           "3. [The toolchain's runtime](#the-toolchains-runtime)"]
    sections = []
    if "rune" in names:
        sections.append("[Rune and its fonts](#rune-and-its-fonts)")
    if "sorello-ui" in ours:
        sections.append("[Urbanist](#urbanist)")
    sections.append("[The speech model](#the-speech-model)")
    sections.append("[Licence texts](#licence-texts)")
    out += ["%d. %s" % (index + 4, section) for index, section in enumerate(sections)]

    out += ["", "## Rust crates", "",
            "Every crate the executable is built from on ARM64 or x64, with the licence it declares and the texts "
            "it ships (numbered below). A crate marked * ships no licence file; the text given is the standard "
            "text of the licence it declares.", "",
            "| Crate | Version | Licence | Texts |", "|---|---|---|---|"]
    for (name, version), expression, numbers, standard in rows:
        out.append("| %s%s | %s | %s | %s |" % (name, " *" if standard else "", version, expression,
                                                ", ".join(str(n) for n in numbers)))
    out += ["", "## The Rust standard library", "",
            "The executable contains the Rust standard library of %s, licensed under the Apache License 2.0 or the "
            "MIT licence, at your option, with parts under other permissive licences. Its full notices, the "
            "toolchain's `COPYRIGHT-library.html`, are beside the executable as `%s`." % (rustc, STD_NOTICES_NAME),
            "", "## The toolchain's runtime", "",
            "The executable is linked statically with llvm-mingw's startup code and runtime support from the "
            "mingw-w64 project, and with LLVM's libunwind.", "",
            "### mingw-w64 runtime", "", fence(mingw_runtime),
            "### LLVM (libunwind)", "",
            "Apache License 2.0 with LLVM Exceptions. The exception waives the notice requirement for compiled "
            "code; the licence is reproduced for completeness.", "", fence(llvm)]
    if "rune" in names:
        rune = [p for k, p in packages.items() if k[0] == "rune"][0]
        root = os.path.dirname(rune["manifest_path"])
        while not os.path.exists(os.path.join(root, ".cargo-ok")):
            root = os.path.dirname(root)
        out += ["## Rune and its fonts", "", "### Rune's third-party notices", "",
                fence(read(os.path.join(root, "THIRD_PARTY_NOTICES.md")))]
        assets = os.path.join(root, "crates", "rune", "assets")
        for name in sorted(n for n in os.listdir(assets) if n.endswith("-LICENSE.txt")):
            out += ["### %s (in Rune's assets)" % name[:-len("-LICENSE.txt")], "",
                    fence(read(os.path.join(assets, name)))]
    if "sorello-ui" in ours:
        out += ["## Urbanist", "", fence(read(os.path.join(REPOSITORY, "Resources", "Fonts", "Urbanist-OFL.txt")))]
    pin = model_pin()
    out += ["## The speech model", "",
            "Sorello downloads its speech model, %s, during setup, from" % pin["model"],
            "%s." % pin["source"],
            "Its notices, as published in that repository (%s) at that revision:" % pin["repository"], ""]
    for name in ("NOTICE", "LICENSE"):
        out += ["### %s" % name, "", fence(read(os.path.join(MODEL_NOTICES, name)))]
    out += ["## Licence texts", ""]
    for digest in order:
        number, text, users = texts[digest]
        out += ["### Text %d" % number, "", "Used by: %s." % ", ".join(users), "", fence(text)]
    return "\n".join(out).rstrip("\n") + "\n"


def main():
    text = generate()
    if "--check" in sys.argv:
        try:
            current = open(OUTPUT, encoding="utf-8").read()
        except OSError:
            current = None
        if current != text:
            print("notices: ThirdPartyNotices.md is out of date; run `make -C windows notices`", file=sys.stderr)
            return 1
        print("notices: ThirdPartyNotices.md is current")
        return 0
    with open(OUTPUT, "w", encoding="utf-8") as handle:
        handle.write(text)
    print("notices: wrote ThirdPartyNotices.md (%d bytes)" % len(text.encode()))
    return 0


if __name__ == "__main__":
    sys.exit(main())

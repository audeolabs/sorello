#!/usr/bin/env python3
"""A lint for the rules of Sorello for Windows that the compiler cannot check.

Each rule below carries the reason it exists and the ruling or section of windows/ARCHITECTURE.md it guards
(`ruling A11` names an entry in that file's appendix, "Decisions"). It catches the obvious mistakes and fails with the
offending places. It does not prove the invariants; review does.

Rules about code read Rust code only: comments and the text of string and character literals are ignored. Rules
marked "outside tests" also skip items under `#[cfg(test)]` and the files such an item names (`mod tests;`).

    python3 check-rules.py              check windows/ (the folder above this script)
    python3 check-rules.py --root DIR   check another copy of it
    python3 check-rules.py --self-test  run the lint's own cases

Runs on Python 3.11 or later (it reads Cargo.toml files with tomllib), on macOS and Linux, with no other dependency.
"""
import os
import re
import sys
import tomllib

HERE = os.path.dirname(os.path.abspath(__file__))

# ---------------------------------------------------------------------------------------------------------------
# The workspace's kinds of crate (ARCHITECTURE.md, section 2's crate table).

PURE = ("sorello-core", "sorello-text", "sorello-design", "sorello-chunk")
# The executable that is packaged. Everything it reaches is "the shipped graph".
SHIPPED = "sorello"
# The developer executables: never packaged, and the only crates that may print (ruling A11). This is the one list of
# them; the Makefile names no crate but the shipped one, so a new member needs no other change.
DEVELOPER_TOOLS = ("sorello-snapshots", "sorello-sim", "sorello-transcribe")
# Who may name Rune: the UI, the composition that holds Rune's handles, and the developer executables (A11, U13).
RUNE_CRATES = ("sorello-ui", "sorello-app") + DEVELOPER_TOOLS
ENGINE_CRATES = ("sorello-kernels", "sorello-engine")
ALLOWED_EXTERNAL = ("serde", "serde_json", "sha2", "unicode-normalization", "unicode-properties",
                    "unicode-segmentation", "windows", "windows-core", "rune", "rune-kit-core")
UNICODE = ("unicode-normalization", "unicode-properties", "unicode-segmentation")
# What sorello-ui may not know about: the session, speech, storage, the adapters and the app (ruling U13).
UI_MUST_NOT_KNOW = ("sorello-core", "sorello-engine", "sorello-kernels", "sorello-chunk", "sorello-model",
                    "sorello-persistence", "sorello-app")


def is_adapter(crate):
    return crate.startswith("sorello-win-")


def win32_half(crate, relative):
    """Whether a file of an adapter crate is in its Win32 half: `src/win/`, `src/win32/` or `src/win32.rs`."""
    return is_adapter(crate) and re.match(r"src/(win|win32)/|src/win32\.rs$", relative) is not None


# ---------------------------------------------------------------------------------------------------------------
# Reading Rust.

def strip_rust(src):
    """`src` with comments and the text of string and character literals replaced by spaces; line breaks kept, so
    line numbers hold. Quotes stay, so a literal still separates what is around it."""
    out = list(src)
    n = len(src)

    def blank(a, b):
        for k in range(a, min(b, n)):
            if out[k] != "\n":
                out[k] = " "

    i = 0
    while i < n:
        c = src[i]
        if src.startswith("//", i):
            end = src.find("\n", i)
            end = n if end < 0 else end
            blank(i, end)
            i = end
        elif src.startswith("/*", i):
            depth, j = 1, i + 2
            while j < n and depth:
                if src.startswith("/*", j):
                    depth, j = depth + 1, j + 2
                elif src.startswith("*/", j):
                    depth, j = depth - 1, j + 2
                else:
                    j += 1
            blank(i, j)
            i = j
        elif re.match(r'(?:b|c)?r(#*)"', src[i:i + 260]) and (i == 0 or not is_word(src[i - 1])):
            match = re.match(r'(?:b|c)?r(#*)"', src[i:])
            closer = '"' + match.group(1)
            start = i + match.end()
            end = src.find(closer, start)
            end = n if end < 0 else end
            blank(start, end)
            i = end + len(closer)
        elif c == '"' or (c in "bc" and src.startswith('"', i + 1) and (i == 0 or not is_word(src[i - 1]))):
            start = i + (1 if c == '"' else 2)
            j = start
            while j < n and src[j] != '"':
                j += 2 if src[j] == "\\" else 1
            blank(start, j)
            i = j + 1
        elif c == "'":
            # A character literal ('x', '\n', '\u{1F600}', b'x'), or a lifetime or label ('a), which is code.
            if src.startswith("\\", i + 1):
                end = src.find("'", i + 2)
                end = n if end < 0 else end
                blank(i + 1, end)
                i = end + 1
            elif i + 2 < n and src[i + 2] == "'" :
                blank(i + 1, i + 2)
                i += 3
            elif i + 1 < n and ord(src[i + 1]) > 0x7F:
                end = src.find("'", i + 1)
                if 0 < end <= i + 5:
                    blank(i + 1, end)
                    i = end + 1
                else:
                    i += 1
            else:
                i += 1
        else:
            i += 1
    return "".join(out)


def is_word(character):
    return character == "_" or character.isalnum()


def matching(code, open_at):
    """The index just past the bracket that closes the one at `open_at`, or the end of `code`."""
    pairs = {"{": "}", "(": ")", "[": "]", "<": ">"}
    opener, closer = code[open_at], pairs[code[open_at]]
    depth = 0
    for k in range(open_at, len(code)):
        if code[k] == opener:
            depth += 1
        elif code[k] == closer:
            depth -= 1
            if depth == 0:
                return k + 1
    return len(code)


CFG_TEST = re.compile(r"#\s*\[\s*cfg\s*\(\s*test\s*\)\s*\]")


def without_tests(code):
    """`code` (already stripped) with every `#[cfg(test)]` item blanked, and the module files those items name."""
    return without_cfg(code, CFG_TEST)


def without_cfg(code, cfg):
    """`code` (already stripped) with every item under the attribute `cfg` matches blanked, and the module files
    those items name."""
    out = list(code)
    named = []
    for match in cfg.finditer(code):
        k = match.end()
        while True:
            while k < len(code) and code[k].isspace():
                k += 1
            if code.startswith("#", k):
                bracket = code.find("[", k)
                k = matching(code, bracket) if bracket >= 0 else len(code)
            else:
                break
        brace, semi = code.find("{", k), code.find(";", k)
        if semi >= 0 and (brace < 0 or semi < brace):
            module = re.match(r"(?:pub(?:\([^)]*\))?\s+)?mod\s+(\w+)\s*;", code[k:semi + 1])
            if module:
                named.append(module.group(1))
            end = semi + 1
        else:
            end = matching(code, brace) if brace >= 0 else len(code)
        for x in range(match.start(), end):
            if out[x] != "\n":
                out[x] = " "
    return "".join(out), named


def line_of(text, offset):
    return text.count("\n", 0, offset) + 1


# ---------------------------------------------------------------------------------------------------------------
# The tree: every file the rules read, as {path relative to windows/: text}.

SKIP_DIRECTORIES = {"target", "build", ".git"}
TEXT_SUFFIXES = (".rs", ".toml", ".py", ".sh", ".md", ".rc", ".manifest", ".json", ".yml", ".yaml", ".txt")


def read_tree(root):
    files = {}
    for directory, subdirectories, names in os.walk(root):
        subdirectories[:] = sorted(d for d in subdirectories if d not in SKIP_DIRECTORIES)
        for name in sorted(names):
            path = os.path.join(directory, name)
            relative = os.path.relpath(path, root).replace(os.sep, "/")
            if name == "Makefile" or name.endswith(TEXT_SUFFIXES):
                try:
                    with open(path, encoding="utf-8") as handle:
                        files[relative] = handle.read()
                except (UnicodeDecodeError, OSError):
                    files[relative] = None
            else:
                files[relative] = None
    return files


class Workspace:
    """The crates of a tree: each crate's manifest, and each Rust file read three ways."""

    def __init__(self, files):
        self.files = files
        self.crates = {}
        self.manifests = {}
        for path, text in files.items():
            match = re.match(r"crates/([^/]+)/Cargo\.toml$", path)
            if match and text is not None:
                manifest = tomllib.loads(text)
                name = manifest.get("package", {}).get("name", match.group(1))
                self.crates[name] = "crates/%s/" % match.group(1)
                self.manifests[name] = (path, manifest)
        self.rust = []  # (crate, path relative to the crate, path, source, code, code outside tests)
        test_only = set()
        for crate, base in sorted(self.crates.items()):
            for path, text in sorted(files.items()):
                if not path.startswith(base) or not path.endswith(".rs") or text is None:
                    continue
                code = strip_rust(text)
                outside, named = without_tests(code)
                relative = path[len(base):]
                folder = os.path.dirname(relative)
                stem = os.path.splitext(os.path.basename(relative))[0]
                if stem not in ("lib", "main", "mod"):
                    folder = os.path.join(folder, stem)
                for module in named:
                    test_only.add(base + os.path.join(folder, module + ".rs").replace(os.sep, "/"))
                    test_only.add(base + os.path.join(folder, module, "mod.rs").replace(os.sep, "/"))
                self.rust.append([crate, relative, path, text, code, outside])
        for entry in self.rust:
            if entry[2] in test_only:
                entry[5] = re.sub(r"[^\n]", " ", entry[5])

    def sources(self, crates=None, only_src=True):
        for crate, relative, path, text, code, outside in self.rust:
            if crates is not None and crate not in crates:
                continue
            if only_src and not relative.startswith("src/"):
                continue
            yield crate, relative, path, text, code, outside


def dependency_tables(manifest):
    """(kind, table) for every dependency table of a crate manifest: kind is normal, dev or build."""
    for key, kind in (("dependencies", "normal"), ("dev-dependencies", "dev"), ("build-dependencies", "build")):
        if key in manifest:
            yield kind, key, manifest[key]
    for cfg, target in manifest.get("target", {}).items():
        for key, kind in (("dependencies", "normal"), ("dev-dependencies", "dev"), ("build-dependencies", "build")):
            if key in target:
                yield kind, "target.%s.%s" % (cfg, key), target[key]


def package_of(name, spec):
    return spec.get("package", name) if isinstance(spec, dict) else name


def features_of(spec):
    return spec.get("features", []) if isinstance(spec, dict) else []


# ---------------------------------------------------------------------------------------------------------------
# The rules. Each yields (rule, place); place is "path:line: text" or "path: what".

RULES = {}


def rule(key, text):
    def register(function):
        RULES[key] = (text, function)
        return function
    return register


def find(pattern, workspace, crates=None, outside_tests=True, only_src=True, skip=lambda crate, relative: False):
    for crate, relative, path, text, code, outside in workspace.sources(crates, only_src):
        if skip(crate, relative):
            continue
        body = outside if outside_tests else code
        for match in pattern.finditer(body):
            number = line_of(body, match.start())
            yield "%s:%d: %s" % (path, number, text.split("\n")[number - 1].strip())


@rule("dependencies", "a crate depends only on the crates ARCHITECTURE.md lists (section 2, \"Dependencies\")")
def dependencies_rule(workspace):
    for crate, (path, manifest) in sorted(workspace.manifests.items()):
        for _, where, table in dependency_tables(manifest):
            for name, spec in table.items():
                package = package_of(name, spec)
                if not package.startswith("sorello") and package not in ALLOWED_EXTERNAL:
                    yield "%s: [%s] %s" % (path, where, package)


@rule("windows-crate", "only sorello-win-* name `windows` or `windows-core`, and only under cfg(windows) (rulings B3, B8)")
def windows_crate_rule(workspace):
    for crate, (path, manifest) in sorted(workspace.manifests.items()):
        for _, where, table in dependency_tables(manifest):
            for name, spec in table.items():
                if package_of(name, spec) in ("windows", "windows-core"):
                    if not is_adapter(crate) or not where.startswith("target.cfg(windows)."):
                        yield "%s: [%s] %s" % (path, where, package_of(name, spec))


@rule("rune", "only sorello-ui, sorello-app and the developer executables name Rune; no adapter does (rulings "
              "U13, A11)")
def rune_rule(workspace):
    for crate, (path, manifest) in sorted(workspace.manifests.items()):
        for _, where, table in dependency_tables(manifest):
            for name, spec in table.items():
                if package_of(name, spec).startswith("rune") and crate not in RUNE_CRATES:
                    yield "%s: [%s] %s" % (path, where, package_of(name, spec))


@rule("pure", "pure crates depend on nothing but the unicode-* crates, and serde_json for their tests "
              "(ARCHITECTURE.md, section 2, \"The layering\")")
def pure_rule(workspace):
    for crate in PURE:
        if crate not in workspace.manifests:
            continue
        path, manifest = workspace.manifests[crate]
        for kind, where, table in dependency_tables(manifest):
            for name, spec in table.items():
                package = package_of(name, spec)
                allowed = package in UNICODE or (kind == "dev" and package in ("serde_json", crate))
                if not allowed:
                    yield "%s: [%s] %s" % (path, where, package)


@rule("adapters", "an adapter never depends on another adapter; the composition joins them "
                  "(ARCHITECTURE.md, section 2, \"The layering\")")
def adapters_rule(workspace):
    for crate, (path, manifest) in sorted(workspace.manifests.items()):
        if not is_adapter(crate):
            continue
        for _, where, table in dependency_tables(manifest):
            for name, spec in table.items():
                if is_adapter(package_of(name, spec)) and package_of(name, spec) != crate:
                    yield "%s: [%s] %s" % (path, where, package_of(name, spec))


def workspace_closure(workspace, crate):
    """The workspace crates `crate` reaches through normal dependencies."""
    seen, stack = set(), [crate]
    while stack:
        current = stack.pop()
        if current not in workspace.manifests:
            continue
        for kind, _, table in dependency_tables(workspace.manifests[current][1]):
            for name, spec in table.items():
                package = package_of(name, spec)
                if kind == "normal" and package.startswith("sorello") and package not in seen:
                    seen.add(package)
                    stack.append(package)
    return seen


@rule("engine-core", "the engine does not depend on sorello-core, even through another crate "
                     "(ARCHITECTURE.md, section 2, \"The layering\")")
def engine_core_rule(workspace):
    for crate in ENGINE_CRATES:
        if crate in workspace.manifests and "sorello-core" in workspace_closure(workspace, crate):
            yield "%s: reaches sorello-core" % workspace.manifests[crate][0]


@rule("ui-knows", "sorello-ui knows nothing of the session, speech, storage, the adapters or the app (ruling U13)")
def ui_rule(workspace):
    if "sorello-ui" not in workspace.manifests:
        return
    path = workspace.manifests["sorello-ui"][0]
    for package in sorted(workspace_closure(workspace, "sorello-ui")):
        if package in UI_MUST_NOT_KNOW or is_adapter(package):
            yield "%s: reaches %s" % (path, package)


@rule("network-feature", "only sorello-win-shell turns on a Win32 networking API (ARCHITECTURE.md, section 11)")
def network_feature_rule(workspace):
    for crate, (path, manifest) in sorted(workspace.manifests.items()):
        for _, where, table in dependency_tables(manifest):
            for name, spec in table.items():
                for feature in features_of(spec):
                    if feature.startswith("Win32_Networking") and crate != "sorello-win-shell":
                        yield "%s: [%s] %s feature %s" % (path, where, package_of(name, spec), feature)


UNSAFE = re.compile(r"\bunsafe\b")
FORBID_UNSAFE = re.compile(r"#!\s*\[\s*forbid\s*\(\s*unsafe_code\s*\)\s*\]")


@rule("unsafe", "`unsafe` only in the SIMD tiers' neon.rs files and the adapters' Win32 halves (ARCHITECTURE.md, "
                "section 2, \"The rule checks\"; section 5, \"The kernels and their tiers\")")
def unsafe_rule(workspace):
    def allowed(crate, relative):
        if crate == "sorello-kernels":
            return os.path.basename(relative) == "neon.rs"
        return win32_half(crate, relative)
    yield from find(UNSAFE, workspace, outside_tests=False, only_src=False, skip=allowed)


@rule("forbid-unsafe", "every crate but the kernels and the adapters says #![forbid(unsafe_code)] "
                       "(ARCHITECTURE.md, section 2, \"The layering\")")
def forbid_unsafe_rule(workspace):
    for crate, relative, path, text, code, outside in workspace.sources():
        if crate == "sorello-kernels" or is_adapter(crate) or relative not in ("src/lib.rs", "src/main.rs"):
            continue
        if not FORBID_UNSAFE.search(code):
            yield "%s: no #![forbid(unsafe_code)]" % path


NETWORK = re.compile(r"\b(?:std|core)::net\b|\b(?:TcpStream|TcpListener|UdpSocket|ToSocketAddrs|WSAStartup|"
                     r"InternetOpen\w*|URLDownloadToFile\w*|HttpClient)\b|\bNetworking\b")
TRANSPORT_FILE = ("sorello-win-shell", "src/win32/winhttp.rs")


@rule("network", "no network API outside the one transport file, win-shell's win32/winhttp.rs (ARCHITECTURE.md, "
                 "section 11)")
def network_rule(workspace):
    yield from find(NETWORK, workspace, outside_tests=False, only_src=False,
                    skip=lambda crate, relative: (crate, relative) == TRANSPORT_FILE)


FILE_IO = re.compile(r"\bstd::fs\b|\bfs::|\bFile\b|\bOpenOptions\b|\b(?:CreateFile|ReadFile|WriteFile|DeleteFile|"
                     r"CopyFile|MoveFile)\w*")
NO_FILES = PURE + ("sorello-ui", "sorello-win-capture")
DICTIONARY_FILE = ("sorello-dictionary", "src/store.rs")


@rule("file-io", "no file I/O in the pure crates, the UI or capture, and in the dictionary only in its store "
                 "(ARCHITECTURE.md, section 2; ruling U13; section 7, \"Audio capture\")")
def file_io_rule(workspace):
    yield from find(FILE_IO, workspace, crates=NO_FILES + ("sorello-dictionary",),
                    skip=lambda crate, relative: (crate, relative) == DICTIONARY_FILE)


FILE_POLICY_CODES = re.compile(r"\b(?:ERROR_)?(?:SHARING_VIOLATION|LOCK_VIOLATION|USER_MAPPED_FILE)\b")
TEMPORARY_NAME = re.compile(r'"[^"\n]*\.tmp"')


@rule("file-policy", "only sorello-files names the Win32 errors of a file another process holds, or a temporary "
                     "file's name: it is the one home of file policy (ruling F1)")
def file_policy_rule(workspace):
    for crate, relative, path, text, code, outside in workspace.sources():
        if crate == "sorello-files":
            continue
        found = [m.start() for m in FILE_POLICY_CODES.finditer(outside)]
        # A literal's text is blanked in `outside` but its opening quote is kept, so a match in the source that
        # starts on a kept quote is a literal in code, not one in a comment or a test.
        found += [m.start() for m in TEMPORARY_NAME.finditer(text) if outside[m.start()] == '"']
        for start in sorted(found):
            number = line_of(text, start)
            yield "%s:%d: %s" % (path, number, text.split("\n")[number - 1].strip())


PRINTING = re.compile(r"\b(?:e?println|e?print|dbg)!|\bstd::io::std(?:out|err)\b|\bio::std(?:out|err)\b|"
                      r"\bOutputDebugString\w*|\b(?:log|tracing)::")
MAY_PRINT = (("sorello", "src/elsewhere.rs"),)
# The `sorello` executable's diagnostics sink, which writes each event to standard error in a debug build and drops
# it in a release build (ruling A20): it may print, but only inside items under exactly `#[cfg(debug_assertions)]`.
DEBUG_SINK = ("sorello-app", "src/windows/diagnostics.rs")
CFG_DEBUG = re.compile(r"#\s*\[\s*cfg\s*\(\s*debug_assertions\s*\)\s*\]")


@rule("print", "nothing is printed or logged outside the developer executables, but by the debug build's diagnostics "
               "sink (ARCHITECTURE.md, section 11; rulings W18, A11, A20)")
def print_rule(workspace):
    yield from find(PRINTING, workspace,
                    skip=lambda crate, relative: (crate in DEVELOPER_TOOLS or (crate, relative) in MAY_PRINT
                                                  or (crate, relative) == DEBUG_SINK))
    for crate, relative, path, text, code, outside in workspace.sources([DEBUG_SINK[0]]):
        if relative != DEBUG_SINK[1]:
            continue
        release, _ = without_cfg(outside, CFG_DEBUG)
        for match in PRINTING.finditer(release):
            number = line_of(release, match.start())
            yield "%s:%d: %s" % (path, number, text.split("\n")[number - 1].strip())


LEAK = re.compile(r"(?:\.|::)leak\s*\(")
INTO_RAW = re.compile(r"\bBox::into_raw\b")


def event_type_names(workspace):
    """Every type that implements DiagnosticEvent, and every workspace type inside one."""
    defs, seen = definitions(workspace), set()
    for crate, relative, path, text, code, outside in workspace.sources():
        for match in IMPL_EVENT.finditer(code):
            check_type(match.group(1), crate, defs, seen)
    return {name for _, name in seen}


@rule("leak", "no leaked memory where diagnostic events are defined or built: a leaked &'static str is how text "
              "could be smuggled into one (ARCHITECTURE.md, section 3, \"Diagnostics\"). Handing Win32 a pointer "
              "is not that, and the Win32 halves may")
def leak_rule(workspace):
    names = event_type_names(workspace)
    if not names:
        return
    naming = re.compile(r"\b(?:%s)\b" % "|".join(sorted(map(re.escape, names))))
    for crate, relative, path, text, code, outside in workspace.sources():
        if not naming.search(outside):
            continue
        patterns = [LEAK] if win32_half(crate, relative) else [LEAK, INTO_RAW]
        for pattern in patterns:
            for match in pattern.finditer(outside):
                number = line_of(outside, match.start())
                yield "%s:%d: %s" % (path, number, text.split("\n")[number - 1].strip())


LEFTOVER = re.compile(r"\b(?:todo|unimplemented|unwritten|dbg)!\s*[\(\[\{]")


@rule("leftover", "no unfinished work left: todo!, unimplemented!, unwritten! or dbg! (ARCHITECTURE.md, "
                  "section 2, \"The rule checks\")")
def leftover_rule(workspace):
    yield from find(LEFTOVER, workspace, outside_tests=False, only_src=False)


TRANSCENDENTAL = r"exp|exp2|exp_m1|ln|ln_1p|log2|log10|sin|cos|tan|sinh|cosh|tanh|atan|cbrt|powf|powi|log|hypot|atan2"
# Refused everywhere outside kernels' math/: the f32 library functions and the fused or rounding intrinsics, which on
# baseline x86-64 are calls into the C runtime (ARCHITECTURE.md, section 5, "The kernels and their tiers"; ruling E17).
F32_MATH = re.compile(r"\b(?:mul_add|round_ties_even)\b|\bf32::(?:%s|max|min)\b" % TRANSCENDENTAL)
# Library calls whose type a lint cannot see (`x.sin()`), and the f64 forms: allowed only in the table builders.
LIBRARY_MATH = re.compile(r"\bf64::(?:%s|max|min)\b|\.(?:exp|exp2|exp_m1|ln|ln_1p|log2|log10|sin|cos|tan|sinh|cosh|"
                          r"tanh|atan|cbrt)\(\s*\)|\.(?:powf|powi|log|hypot|atan2)\(" % TRANSCENDENTAL)
# The files that build a constant table in f64 exactly as the specification defines it, each with the test, in the
# same file, that pins the whole table by its SHA-256. A C runtime that rounded differently would fail that test on
# its target, so the bits cannot drift unseen. The allowance lasts only while the test exists.
TABLE_BUILDERS = {
    ("sorello-engine", "src/encoder/position.rs"): (
        "the_table_is_the_specified_one", "the relative position table (part 2, 6.4)"),
    ("sorello-engine", "src/frontend.rs"): (
        "the_basis_has_the_specified_hash", "the front end's DFT basis (part 1)"),
}


@rule("engine-math", "the engine's arithmetic goes through kernels' math/, never the C runtime's f32 functions or a "
                     "fused multiply-add of its own; f64 tables are built only where a hash test pins them (rulings "
                     "E4, E9, E17)")
def engine_math_rule(workspace):
    def in_math(crate, relative):
        return crate == "sorello-kernels" and relative.startswith("src/math/")
    yield from find(F32_MATH, workspace, crates=ENGINE_CRATES, skip=in_math)

    def allowed(crate, relative):
        builder = TABLE_BUILDERS.get((crate, relative))
        return in_math(crate, relative) or (builder is not None and pinned(crate, relative, builder[0]))

    def pinned(crate, relative, test):
        for c, r, path, text, code, outside in workspace.sources([crate]):
            if r == relative:
                return re.search(r"#\s*\[\s*test\s*\](?:\s*#\s*\[[^\]]*\])*\s*fn\s+%s\b" % test, code) is not None
        return False
    yield from find(LIBRARY_MATH, workspace, crates=ENGINE_CRATES, skip=allowed)


AVX = re.compile(r"\bavx2\b|\b_mm256_\w+|\b_mm512_\w+|\b(?:core|std)::arch::x86(?:_64)?\b")


@rule("avx2", "no AVX2 code in v0: SIMD that has never run is not shipped (ruling E14)")
def avx_rule(workspace):
    yield from find(AVX, workspace, outside_tests=False, only_src=False)


RUNE_HOOKS = re.compile(r"\bglobal_(?:shortcut|double_press)\w*|\bOverlayInput\s*::\s*Regions\b")


@rule("rune-hooks", "Rune's global shortcut hook and its region input are not used: both run global hooks "
                    "Sorello does not want (rulings U8, U11)")
def rune_hooks_rule(workspace):
    yield from find(RUNE_HOOKS, workspace, outside_tests=False, only_src=False)


HOST = re.compile(r"huggingface|(?<![\w-])hf\.co\b", re.IGNORECASE)
SOURCE_SUFFIXES = (".rs", ".toml", ".py", ".sh", ".rc", ".manifest")


@rule("host", "no source names the model's host; the pin in Models/model.lock.json does (ruling M1)")
def host_rule(workspace):
    for path, text in sorted(workspace.files.items()):
        if text is None or path.startswith("Models/") or path == "scripts/check-rules.py":
            continue
        if not (path.endswith(SOURCE_SUFFIXES) or os.path.basename(path) == "Makefile"):
            continue
        for number, line in enumerate(text.split("\n"), 1):
            if HOST.search(line):
                yield "%s:%d: %s" % (path, number, line.strip())


PERSONAL_PATH = re.compile(r"(?:/" + r"Users/|/" + r"home/|[A-Za-z]:\\\\?" + r"Users\\\\?)([^/\\\s\"']+)")
# The names a test or a document uses for a person who is nobody (a placeholder, never a real one; ruling B6).
PLACEHOLDER_USERS = ("someone", "x", "user", "username", "name", "example")


@rule("personal-path", "no path of anyone's machine in a committed file, only placeholders (ruling B6)")
def personal_path_rule(workspace):
    for path, text in sorted(workspace.files.items()):
        if text is None or path == "scripts/check-rules.py":
            continue
        for number, line in enumerate(text.split("\n"), 1):
            for match in PERSONAL_PATH.finditer(line):
                user = match.group(1)
                if user.lower() not in PLACEHOLDER_USERS and user[0] not in "<%$":
                    yield "%s:%d: %s" % (path, number, line.strip())
                    break


@rule("fonts", "no font file in the repository: Inter comes with Rune, Urbanist from Resources/Fonts (ruling U9)")
def fonts_rule(workspace):
    for path in sorted(workspace.files):
        if path.lower().endswith((".ttf", ".otf", ".woff", ".woff2", ".ttc")):
            yield path


BASELINE = re.compile(r"target-cpu|\+avx|\+fma|\+sse4|\+bmi")


@rule("x86-baseline", "the x86-64 build is for the baseline instruction set in v0 (ruling E17)")
def baseline_rule(workspace):
    for path, text in sorted(workspace.files.items()):
        if text is None or not (path == "Makefile" or path.startswith(".cargo/")):
            continue
        for number, line in enumerate(text.split("\n"), 1):
            if BASELINE.search(line):
                yield "%s:%d: %s" % (path, number, line.strip())


# Rule D: what a diagnostic event may hold (ARCHITECTURE.md, section 3, "Diagnostics"). An event is
# `Copy + 'static`, which the compiler checks; this checks that nothing in it can carry text.

INTEGERS = ("u8", "u16", "u32", "u64", "u128", "usize", "i8", "i16", "i32", "i64", "i128", "isize")
REFUSED_NAMES = ("str", "char", "String", "Vec", "Box", "Arc", "Rc", "Cow", "PhantomData", "OsString", "OsStr",
                 "PathBuf", "Path", "CString", "CStr")
DURATION = ("Duration", "std::time::Duration", "core::time::Duration")
OPTION = ("Option", "std::option::Option", "core::option::Option")
IMPL_EVENT = re.compile(r"\bimpl\b(?:\s*<[^{;]*?>)?\s+(?:[\w:]*::)?DiagnosticEvent\s+for\s+([\w:]+)")
DEFINITION = re.compile(r"\b(struct|enum|type)\s+(\w+)")


def split_top(text, separator=","):
    parts, depth, start = [], 0, 0
    for k, c in enumerate(text):
        if c in "([{<":
            depth += 1
        elif c in ")]}>":
            depth -= 1
        elif c == separator and depth == 0:
            parts.append(text[start:k])
            start = k + 1
    parts.append(text[start:])
    return [part.strip() for part in parts if part.strip()]


def strip_attributes(text):
    text = text.strip()
    while text.startswith("#"):
        bracket = text.find("[")
        text = text[matching(text, bracket):].strip() if bracket >= 0 else ""
    return re.sub(r"^pub(?:\s*\([^)]*\))?\s+", "", text).strip()


def definitions(workspace):
    """{type name: [(crate, kind, generics, body, place)]} for every struct, enum and type alias in the sources."""
    found = {}
    for crate, relative, path, text, code, outside in workspace.sources():
        for match in DEFINITION.finditer(code):
            kind, name = match.group(1), match.group(2)
            k = match.end()
            while k < len(code) and code[k].isspace():
                k += 1
            generics = ""
            if code.startswith("<", k):
                end = matching(code, k)
                generics, k = code[k:end], end
            rest = code[k:]
            where = "%s:%d" % (path, line_of(code, match.start()))
            if kind == "type":
                end = rest.find(";")
                body = ("alias", rest[:end].strip().lstrip("=").strip())
            else:
                stops = [p for p in (rest.find("{"), rest.find("("), rest.find(";")) if p >= 0]
                if not stops:
                    continue
                at = min(stops)
                if rest[at] == ";":
                    body = ("unit", "")
                else:
                    end = matching(rest, at)
                    body = ("braces" if rest[at] == "{" else "tuple", rest[at + 1:end - 1])
            found.setdefault(name, []).append((crate, kind, generics, body, where))
    return found


def fields_of(kind, body):
    """[(label, type)] for a struct's or enum's fields, every variant's included."""
    shape, inner = body
    if shape == "unit":
        return []
    if shape == "alias":
        return [("=", inner)]
    if kind == "struct":
        return struct_fields(shape, inner, "")
    fields = []
    for variant in split_top(inner):
        variant = strip_attributes(variant)
        name = re.match(r"\w+", variant).group(0) if re.match(r"\w+", variant) else variant
        rest = variant[len(name):].strip()
        if rest.startswith("{"):
            fields += struct_fields("braces", rest[1:matching(rest, 0) - 1], name + ".")
        elif rest.startswith("("):
            fields += struct_fields("tuple", rest[1:matching(rest, 0) - 1], name + ".")
    return fields


def struct_fields(shape, inner, prefix):
    fields = []
    for index, field in enumerate(split_top(inner)):
        field = strip_attributes(field)
        if shape == "braces":
            label, _, ty = field.partition(":")
            fields.append((prefix + label.strip(), ty.strip()))
        else:
            fields.append((prefix + str(index), field))
    return fields


def check_type(text, crate, defs, seen):
    """Why a field of this type could carry text, or None when it cannot."""
    ty = re.sub(r"\s+", " ", text).strip()
    if not ty:
        return "an empty type"
    if ty[0] in "&*":
        return "a reference or pointer (%s)" % ty
    if ty[0] == "[":
        return "an array or slice (%s)" % ty
    if ty[0] == "(":
        return "a tuple (%s); use named fields" % ty
    if "'" in ty:
        return "a lifetime (%s)" % ty
    if re.match(r"(?:unsafe\s+)?(?:extern\s+\S+\s+)?fn\b|impl\b|dyn\b", ty):
        return "a function, impl or trait object (%s)" % ty
    base, args = ty, []
    if "<" in ty:
        at = ty.index("<")
        base, args = ty[:at].strip(), split_top(ty[at + 1:matching(ty, at) - 1])
    last = base.split("::")[-1]
    if last in INTEGERS or last == "bool":
        return None if not args else "%s with parameters" % ty
    if base in DURATION:
        return None
    if base in OPTION and len(args) == 1:
        return check_type(args[0], crate, defs, seen)
    if last in REFUSED_NAMES:
        return "%s, which can hold text or point at it" % ty
    if args:
        return "a generic type (%s)" % ty
    if last == "Self":
        return None
    owner = base.split("::")[0].replace("_", "-") if "::" in base and base.startswith("sorello_") else None
    candidates = defs.get(last, [])
    chosen = ([c for c in candidates if c[0] == owner] if owner else
              [c for c in candidates if c[0] == crate] or [c for c in candidates if c[0] == "sorello-core"]
              or candidates)
    if not chosen:
        return "%s, which is neither an allowed scalar nor a type of the workspace" % ty
    for definition in chosen:
        problem = check_definition(last, definition, defs, seen)
        if problem:
            return problem
    return None


def check_definition(name, definition, defs, seen):
    crate, kind, generics, body, where = definition
    if (crate, name) in seen:
        return None
    seen.add((crate, name))
    if generics:
        return "%s (%s) has generic parameters %s" % (name, where, generics)
    for label, ty in fields_of(kind, body):
        problem = check_type(ty, crate, defs, seen)
        if problem:
            return "%s.%s (%s): %s" % (name, label, where, problem)
    return None


@rule("diagnostic-fields", "a diagnostic event holds only integers, bools, durations, options of them and "
                           "workspace types made of them, so it cannot carry text "
                           "(ARCHITECTURE.md, section 3, \"Diagnostics\")")
def diagnostic_fields_rule(workspace):
    defs = definitions(workspace)
    for crate, relative, path, text, code, outside in workspace.sources():
        for match in IMPL_EVENT.finditer(code):
            name = match.group(1).split("::")[-1]
            problem = check_type(match.group(1), crate, defs, set())
            if problem:
                yield "%s:%d: %s: %s" % (path, line_of(code, match.start()), name, problem)


# Fakes that must never reach a shipped build: each is a feature of one crate, turned on only where the rule allows.

def gated_feature(workspace, feature, owners):
    """Every place `feature` of one of `owners` is turned on other than in dev-dependencies or by a developer
    executable: a dependency entry, another crate's feature that implies it, an owner's feature that implies it or
    that it implies, or the workspace's dependency table (which would turn it on for every crate inheriting the
    entry). A crate that is not an owner has no such feature to turn on."""
    for crate, (path, manifest) in sorted(workspace.manifests.items()):
        aliases = set()
        for kind, where, table in dependency_tables(manifest):
            for name, spec in table.items():
                package = package_of(name, spec)
                if package in owners:
                    aliases.add(name)
                    if feature in features_of(spec) and kind != "dev" and crate not in DEVELOPER_TOOLS:
                        yield "%s: [%s] %s with %s" % (path, where, package, feature)
                elif feature in features_of(spec):
                    yield "%s: [%s] %s with %s, which only %s may have" % (path, where, package, feature,
                                                                          " and ".join(owners))
        for name, implies in manifest.get("features", {}).items():
            for item in implies:
                if crate in owners and ((name == feature and implies) or (name != feature and item == feature)):
                    yield "%s: [features] %s = %s" % (path, name, implies)
                    break
                if "/" in item and item.split("/")[0].rstrip("?") in aliases and item.endswith("/" + feature):
                    yield "%s: [features] %s implies %s" % (path, name, item)
    root = workspace.files.get("Cargo.toml")
    if root:
        for name, spec in tomllib.loads(root).get("workspace", {}).get("dependencies", {}).items():
            if feature in features_of(spec):
                yield "Cargo.toml: [workspace.dependencies] %s with %s" % (name, feature)


# The crates whose fakes are features, and the feature's name. Only these crates may have such a feature.
TESTKIT_OWNERS = ("sorello-core", "sorello-model")
SIMULATED_OWNERS = ("sorello-app",)


@rule("testkit", "the core's and the model's test kits are turned on only in dev-dependencies and by developer "
                 "executables (ARCHITECTURE.md, section 3, \"Testing against the session\"; ruling A5)")
def testkit_rule(workspace):
    yield from gated_feature(workspace, "testkit", TESTKIT_OWNERS)


@rule("simulated", "sorello-app's simulated platform is turned on only in dev-dependencies and by developer "
                   "executables (ruling A10)")
def simulated_rule(workspace):
    yield from gated_feature(workspace, "simulated", SIMULATED_OWNERS)


@rule("release-build", "the shipped executable is built alone, by name, so Cargo cannot unify a test-only feature "
                       "into it (ARCHITECTURE.md, section 3, \"Testing against the session\"; ruling A10)")
def release_build_rule(workspace):
    makefile = workspace.files.get("Makefile") or ""
    builds = [(number, line.strip()) for number, line in enumerate(makefile.split("\n"), 1)
              if re.search(r"\bcargo\b|\$\(CARGO\)", line) and re.search(r"\bbuild\b.*--release", line)]
    if not builds:
        yield "Makefile: no line builds the release executable, so its flags cannot be checked"
    for number, line in builds:
        # Every package the line names, so a second one (whose features Cargo would unify into the executable's
        # graph) is refused as surely as a missing one.
        packages = re.findall(r"(?:-p|--package)(?:\s+|=)([^\s;]+)", line)
        if re.search(r"--all-targets|--tests\b|--benches\b|--examples\b|--workspace\b|--all\b|--features\b|"
                     r"--all-features\b|-F\b", line) or packages != [SHIPPED]:
            yield "Makefile:%d: %s" % (number, line)


SINK = re.compile(r"\bDiagnostics::new\s*\(")


def shipped_graph(workspace):
    if SHIPPED not in workspace.manifests:
        return set()
    return workspace_closure(workspace, SHIPPED) | {SHIPPED}


@rule("never-packaged", "no developer executable is in the shipped executable's graph (ruling A11)")
def never_packaged_rule(workspace):
    for crate in sorted(shipped_graph(workspace) & set(DEVELOPER_TOOLS)):
        yield "%s: reaches %s" % (workspace.manifests[SHIPPED][0], crate)


@rule("shipped-diagnostics", "in the shipped graph, no code that makes a diagnostics sink touches files: the packaged "
                             "app's sink drops every event, and nothing is kept on disk (ruling A9)")
def shipped_diagnostics_rule(workspace):
    for crate, relative, path, text, code, outside in workspace.sources(shipped_graph(workspace)):
        if SINK.search(outside):
            for match in FILE_IO.finditer(outside):
                number = line_of(outside, match.start())
                yield "%s:%d: %s" % (path, number, text.split("\n")[number - 1].strip())


# ---------------------------------------------------------------------------------------------------------------

def lint(files):
    workspace = Workspace(files)
    problems = []
    for key, (text, function) in RULES.items():
        for place in function(workspace):
            problems.append((key, place))
    return problems


def report(problems):
    by_rule = {}
    for key, place in problems:
        by_rule.setdefault(key, []).append(place)
    for key, places in by_rule.items():
        print("check-rules: %s: %s" % (key, RULES[key][0]), file=sys.stderr)
        for place in places:
            print("    " + place, file=sys.stderr)


def self_test():
    manifest = ('[package]\nname = "%s"\n%s\n')

    def tree(crate="sorello-text", src="", path="src/lib.rs", cargo="", extra=None):
        files = {
            "Cargo.toml": '[workspace]\nmembers = []\n',
            "Makefile": "app:\n\t$(CARGO) build --release --locked -p sorello --target $$t\n",
            "crates/%s/Cargo.toml" % crate: manifest % (crate, cargo),
            "crates/%s/%s" % (crate, path): src,
        }
        files.update(extra or {})
        return files

    def keys(files):
        return sorted({key for key, _ in lint(files)})

    forbid = "#![forbid(unsafe_code)]\n"
    event_file = ("use sorello_core::DiagnosticEvent;\npub enum Ev { Code(u8), Inner(Kind) }\npub enum Kind { X }\n"
                  "impl DiagnosticEvent for Ev {}\n")
    names = {
        "EVENT_FILE": event_file,
        "EVENT_LIB": {"crates/sorello-model/src/lib.rs": forbid + event_file},
        "TABLE_SRC": "fn basis() -> f32 { f64::from(1.0f32).sin() as f32 }\n",
        "PINNED": "#[cfg(test)]\nmod tests {\n    /// The whole table's SHA-256.\n    #[test]\n"
                  "    fn the_basis_has_the_specified_hash() {}\n}\n",
        "ENGINE_LIB": {"crates/sorello-engine/src/lib.rs": forbid},
    }
    EVENT_FILE, EVENT_LIB, TABLE_SRC, PINNED, ENGINE_LIB = (names[k] for k in (
        "EVENT_FILE", "EVENT_LIB", "TABLE_SRC", "PINNED", "ENGINE_LIB"))
    cases = [
        # Each case: (what it shows, the tree, the rules it must break and no others).
        ("a clean crate", tree(src=forbid), []),
        ("comments and strings are not code", tree(src=forbid + '// unsafe todo!() println!("x")\n'
                                                   'const S: &str = "unsafe { std::fs }";\n/* nested /* dbg!(x) */ */'),
         []),
        ("a raw string is not code", tree(src=forbid + 'const S: &str = r#"unsafe "quoted" todo!()"#;'), []),
        ("a char literal is not a lifetime", tree(src=forbid + "const Q: char = '\"';\nfn f<'a>(x: &'a u8) {}\n"
                                                  "const U: char = 'é'; fn g() { unsafe_free(); }"), []),
        ("an outside dependency", tree(src=forbid, cargo='[dependencies]\nregex = "1"'),
         ["dependencies", "pure"]),
        ("an outside dev-dependency", tree(crate="sorello-model", src=forbid,
                                           cargo='[dev-dependencies]\ntempfile = "3"'), ["dependencies"]),
        ("a renamed outside dependency", tree(crate="sorello-model", src=forbid,
                                              cargo='[dependencies]\nre = { package = "regex", version = "1" }'),
         ["dependencies"]),
        ("windows outside an adapter", tree(crate="sorello-model", src=forbid,
                                            cargo='[target.\'cfg(windows)\'.dependencies]\nwindows = "0.62"'),
         ["windows-crate"]),
        ("windows in an adapter without cfg", tree(crate="sorello-win-shell", src="",
                                                   cargo='[dependencies]\nwindows = "0.62"'), ["windows-crate"]),
        ("windows in an adapter under cfg(windows)", tree(crate="sorello-win-shell", src="",
                                                          cargo="[target.'cfg(windows)'.dependencies]\n"
                                                                'windows-core = "0.62"'), []),
        ("Rune outside the UI", tree(crate="sorello-win-shell", cargo='[dependencies]\nrune = "1"'), ["rune"]),
        ("Rune in the UI", tree(crate="sorello-ui", src=forbid, cargo='[dependencies]\nrune = "1"'), []),
        ("serde_json in a pure crate's code", tree(src=forbid, cargo='[dependencies]\nserde_json = "1"'), ["pure"]),
        ("serde_json for a pure crate's tests", tree(src=forbid, cargo='[dev-dependencies]\nserde_json = "1"'), []),
        ("an adapter on an adapter", tree(crate="sorello-win-insertion",
                                          cargo='[dependencies]\nsorello-win-shell = { path = "../x" }'),
         ["adapters"]),
        ("the engine reaching the core", dict(tree(crate="sorello-engine", src=forbid,
                                                   cargo='[dependencies]\nsorello-model = { path = "x" }'),
                                              **{"crates/sorello-model/Cargo.toml": manifest % (
                                                  "sorello-model", '[dependencies]\nsorello-core = { path = "x" }'),
                                                 "crates/sorello-model/src/lib.rs": forbid}), ["engine-core"]),
        ("the UI reaching the core", tree(crate="sorello-ui", src=forbid,
                                          cargo='[dependencies]\nsorello-core = { path = "x" }'), ["ui-knows"]),
        ("WinHTTP turned on outside the shell",
         tree(crate="sorello-win-capture", cargo="[target.'cfg(windows)'.dependencies]\n"
                                                 'windows = { version = "0.62", features = ["Win32_Networking_WinHttp"] }'),
         ["network-feature"]),
        ("unsafe in an ordinary crate", tree(src=forbid + "fn f() { unsafe { g() } }"), ["unsafe"]),
        ("unsafe in a kernel's scalar file", tree(crate="sorello-kernels", path="src/dense/scalar.rs",
                                                  src="unsafe fn f() {}"), ["unsafe"]),
        ("unsafe in a kernel's neon file", tree(crate="sorello-kernels", path="src/dense/neon.rs",
                                                src="unsafe fn f() {}"), []),
        ("unsafe in an adapter's pure half", tree(crate="sorello-win-shell", path="src/login.rs",
                                                  src="unsafe fn f() {}"), ["unsafe"]),
        ("unsafe in an adapter's Win32 half", tree(crate="sorello-win-shell", path="src/win32/login.rs",
                                                   src="unsafe fn f() {}"), []),
        ("unsafe in shortcuts' win32.rs", tree(crate="sorello-win-shortcuts", path="src/win32.rs",
                                               src="unsafe fn f() {}"), []),
        ("unsafe in a test", tree(path="tests/t.rs", src="fn f() { unsafe { g() } }",
                                  extra={"crates/sorello-text/src/lib.rs": forbid}), ["unsafe"]),
        ("a crate root without forbid", tree(src="//! x"), ["forbid-unsafe"]),
        ("a forbid in a comment does not count", tree(src="// #![forbid(unsafe_code)]"), ["forbid-unsafe"]),
        ("a socket", tree(crate="sorello-model", src=forbid + "use std::net::TcpStream;"), ["network"]),
        ("WinHTTP outside the transport file", tree(crate="sorello-win-shell", path="src/win32/mod.rs",
                                                    src="use windows::Win32::Networking::WinHttp::*;"),
         ["network"]),
        ("WinHTTP in the transport file", tree(crate="sorello-win-shell", path="src/win32/winhttp.rs",
                                               src="use windows::Win32::Networking::WinHttp::*;"), []),
        ("the transport's name is not a network call", tree(crate="sorello-win-shell", path="src/win32/mod.rs",
                                                            src="pub use winhttp::WinHttpTransport;"), []),
        ("a file read in a pure crate", tree(src=forbid + "fn f() { std::fs::read(\"x\"); }"), ["file-io"]),
        ("a file in capture", tree(crate="sorello-win-capture", path="src/win/capture.rs",
                                   src="use std::fs::File;"), ["file-io"]),
        ("a file read in a pure crate's tests", tree(src=forbid + "#[cfg(test)]\nmod tests {\n fn f() { "
                                                     "std::fs::read(\"x\"); }\n}"), []),
        ("a file in a test module file", tree(src=forbid + "#[cfg(test)]\nmod checks;",
                                              extra={"crates/sorello-text/src/checks.rs": "use std::fs::File;"}),
         []),
        ("the dictionary's store reads files", tree(crate="sorello-dictionary", path="src/store.rs",
                                                    src="use std::fs::File;",
                                                    extra={"crates/sorello-dictionary/src/lib.rs": forbid}), []),
        ("the dictionary elsewhere reads files", tree(crate="sorello-dictionary", path="src/entry.rs",
                                                      src="fn f() { std::fs::read(\"x\"); }",
                                                      extra={"crates/sorello-dictionary/src/lib.rs": forbid}),
         ["file-io"]),
        ("a print in a library", tree(crate="sorello-model", src=forbid + 'fn f() { eprintln!("x"); }'), ["print"]),
        ("a debug string on Windows", tree(crate="sorello-win-shell", path="src/win32/mod.rs",
                                           src="fn f() { OutputDebugStringW(x); }"), ["print"]),
        ("stdout in a library", tree(crate="sorello-model", src=forbid + "fn f() { std::io::stdout(); }"),
         ["print"]),
        ("a print in the snapshots tool", tree(crate="sorello-snapshots", path="src/main.rs",
                                               src=forbid + 'fn main() { println!("x"); }'), []),
        ("a print in a unit test", tree(crate="sorello-model", src=forbid + '#[cfg(test)]\nmod t { fn f() { '
                                        'println!("x"); } }'), []),
        ("the executable's note off Windows", tree(crate="sorello", path="src/elsewhere.rs",
                                                    src='fn main() { eprintln!("x"); }',
                                                    extra={"crates/sorello/src/main.rs": forbid}), []),
        ("a print in the executable's main", tree(crate="sorello", path="src/main.rs",
                                                  src=forbid + 'fn main() { println!("x"); }'), ["print"]),
        # The leak rule reads only where an event is defined or built; EVENT_FILE defines one in sorello-model.
        ("a leak beside an event", tree(crate="sorello-model", src=forbid + EVENT_FILE +
                                        "fn f(s: String) -> &'static str { s.leak() }"), ["leak"]),
        ("a leak where an event is built", tree(crate="sorello-model", path="src/a.rs",
                                                src="fn f(s: String) { d.record(Ev::Code(s.leak().len() as u8)); }",
                                                extra=EVENT_LIB), ["leak"]),
        ("Box::leak beside an event's inner type", tree(crate="sorello-model", path="src/a.rs",
                                                        src="fn f() -> Kind { Box::leak(b); Kind::X }",
                                                        extra=EVENT_LIB), ["leak"]),
        ("into_raw where an event is built", tree(crate="sorello-model", path="src/a.rs",
                                                  src="fn f() { Box::into_raw(b); d.record(Ev::Code(1)); }",
                                                  extra=EVENT_LIB), ["leak"]),
        ("a pointer handed to Win32 where an event is built",
         tree(crate="sorello-win-shell", path="src/win32/a.rs",
              src="fn f() { let p = Box::into_raw(b); d.record(ShellEv::Gone); }",
              extra={"crates/sorello-win-shell/src/lib.rs": "pub enum ShellEv { Gone }\n"
                                                            "impl DiagnosticEvent for ShellEv {}"}), []),
        ("a leak in a Win32 half where an event is built",
         tree(crate="sorello-win-shell", path="src/win32/a.rs", src="fn f() { s.leak(); d.record(ShellEv::Gone); }",
              extra={"crates/sorello-win-shell/src/lib.rs": "pub enum ShellEv { Gone }\n"
                                                            "impl DiagnosticEvent for ShellEv {}"}), ["leak"]),
        ("a leak far from any event", tree(crate="sorello-model", path="src/a.rs",
                                           src="fn f(s: String) -> &'static str { s.leak() }", extra=EVENT_LIB), []),
        ("a leak in a test", tree(crate="sorello-model", src=forbid + EVENT_FILE +
                                  "#[cfg(test)]\nfn f() { s.leak(); }"), []),
        ("todo!", tree(src=forbid + "fn f() { todo!() }"), ["leftover"]),
        ("unwritten! split over lines", tree(src=forbid + "fn f() { unwritten!(\n \"x\") }"), ["leftover"]),
        ("dbg! in a test", tree(path="tests/t.rs", src="fn f() { dbg!(1); }",
                                extra={"crates/sorello-text/src/lib.rs": forbid}), ["leftover"]),
        ("the unwritten! macro's own definition", tree(src=forbid + "macro_rules! unwritten { () => {} }"), []),
        ("mul_add in an engine stage", tree(crate="sorello-engine", src=forbid + "fn f(a: f32) { a.mul_add(b, c); }"),
         ["engine-math"]),
        ("exp in an engine stage", tree(crate="sorello-engine", src=forbid + "fn f(a: f32) -> f32 { a.exp() }"),
         ["engine-math"]),
        ("f64 sin in a table builder with its hash test",
         tree(crate="sorello-engine", path="src/frontend.rs", src=TABLE_SRC + PINNED, extra=ENGINE_LIB), []),
        ("f64 sin in a table builder whose hash test is gone",
         tree(crate="sorello-engine", path="src/frontend.rs", src=TABLE_SRC, extra=ENGINE_LIB), ["engine-math"]),
        ("a hash test of that name that is not a test",
         tree(crate="sorello-engine", path="src/frontend.rs", src=TABLE_SRC + "fn the_basis_has_the_specified_hash() {}",
              extra=ENGINE_LIB), ["engine-math"]),
        ("f64 sin in another engine file", tree(crate="sorello-engine", path="src/decoder.rs",
                                                src=TABLE_SRC + PINNED, extra=ENGINE_LIB), ["engine-math"]),
        ("f32::exp in a table builder", tree(crate="sorello-engine", path="src/frontend.rs",
                                             src=PINNED + "fn g(a: f32) -> f32 { f32::exp(a) }", extra=ENGINE_LIB),
         ["engine-math"]),
        ("mul_add in a table builder", tree(crate="sorello-engine", path="src/frontend.rs",
                                            src=PINNED + "fn g(a: f32) -> f32 { a.mul_add(a, a) }", extra=ENGINE_LIB),
         ["engine-math"]),
        ("f32::max in a kernel", tree(crate="sorello-kernels", path="src/norm/scalar.rs",
                                      src="fn f() { x.iter().fold(0.0, f32::max); }"), ["engine-math"]),
        ("exp in kernels' math", tree(crate="sorello-kernels", path="src/math/scalar.rs",
                                      src="fn f(a: f32) -> f32 { a.exp() }"), []),
        ("integer max is not float maths", tree(crate="sorello-engine", src=forbid + "fn f(a: usize) { a.max(1); }"),
         []),
        ("AVX2", tree(crate="sorello-kernels", path="src/dense/avx2.rs",
                      src="#[target_feature(enable = \"avx2\")]\nfn f() { _mm256_add_ps(a, b); }"), ["avx2"]),
        ("Rune's global shortcut", tree(crate="sorello-app", src=forbid + "fn f() { app.global_shortcut(\"x\", h); }"),
         ["rune-hooks"]),
        ("Rune's region input", tree(crate="sorello-app", src=forbid + "fn f() { o.input(OverlayInput::Regions); }"),
         ["rune-hooks"]),
        ("the model's host in code", tree(crate="sorello-model", src=forbid + 'const U: &str = "https://huggingface.co";'),
         ["host"]),
        ("the model's host in a comment", tree(crate="sorello-model", src=forbid + "// from hf.co"), ["host"]),
        ("the host in the pin", tree(src=forbid, extra={"Models/model.lock.json": '{"u": "https://huggingface.co"}'}),
         []),
        ("the host's name in words", tree(src=forbid + "//! downloaded from Hugging Face"), []),
        ("a personal path", tree(src=forbid + "// see /" + "Users/jdoe/x"), ["personal-path"]),
        ("a personal Windows path", tree(src=forbid, extra={"README.md": "C:\\" + "Users\\jdoe"}),
         ["personal-path"]),
        ("a home folder written as ~", tree(src=forbid, extra={"README.md": "~/workspace/x"}), []),
        ("placeholder people", tree(src=forbid + 'const A: &str = r"C:\\' + 'Users\\someone\\x";\n// /' +
                                    "Users/x and /" + "home/<you>/y"), []),
        ("a Linux home folder", tree(src=forbid, extra={"README.md": "/" + "home/someone2/x"}), ["personal-path"]),
        ("a font", tree(src=forbid, extra={"resources/Inter.ttf": None}), ["fonts"]),
        ("a target CPU", tree(src=forbid, extra={"Makefile": "app:\n\t$(CARGO) build --release -p sorello\n"
                                                             "RUSTFLAGS = -Ctarget-cpu=haswell\n"}),
         ["x86-baseline"]),
        ("testkit in dependencies", tree(crate="sorello-win-shell",
                                         cargo='[dependencies]\nsorello-core = { path = "x", features = ["testkit"] }'),
         ["testkit"]),
        ("testkit in dev-dependencies", tree(crate="sorello-win-shell",
                                             cargo='[dev-dependencies]\nsorello-core = { path = "x", features = '
                                                   '["testkit"] }'), []),
        ("testkit on a crate that has none", tree(crate="sorello-win-shell",
                                                  cargo='[dev-dependencies]\nsorello-persistence = { path = "x", '
                                                        'features = ["testkit"] }'), ["testkit"]),
        ("the model's testkit for tests", tree(crate="sorello-win-shell",
                                               cargo='[dev-dependencies]\nsorello-model = { path = "x", features = '
                                                     '["testkit"] }'), []),
        ("the model's testkit in a library", tree(crate="sorello-win-shell",
                                                  cargo='[dependencies]\nsorello-model = { path = "x", features = '
                                                        '["testkit"] }'), ["testkit"]),
        ("the core's testkit in a developer executable", tree(crate="sorello-sim", path="src/main.rs", src=forbid,
                                                              cargo='[dependencies]\nsorello-core = { path = "x", '
                                                                    'features = ["testkit"] }'), []),
        ("testkit in a target's dependencies", tree(crate="sorello-win-shell",
                                                    cargo="[target.'cfg(windows)'.dependencies]\nsorello-core = "
                                                          '{ path = "x", features = ["testkit"] }'), ["testkit"]),
        ("a feature implying testkit", tree(crate="sorello-win-shell",
                                            cargo='[dependencies]\ncore = { package = "sorello-core", path = "x" }\n'
                                                  '[features]\nfakes = ["core/testkit"]'), ["testkit"]),
        ("the core's own testkit feature", tree(crate="sorello-core", src=forbid,
                                                cargo='[features]\ntestkit = []\n[dev-dependencies]\n'
                                                      'sorello-core = { path = ".", features = ["testkit"] }'), []),
        ("the core turning testkit on by default", tree(crate="sorello-core", src=forbid,
                                                        cargo='[features]\ntestkit = []\ndefault = ["testkit"]'),
         ["testkit"]),
        ("testkit in the workspace's dependencies",
         tree(src=forbid, extra={"Cargo.toml": '[workspace.dependencies]\nsorello-core = { path = "x", features = '
                                               '["testkit"] }'}), ["testkit"]),
        ("a release build of the whole workspace",
         tree(src=forbid, extra={"Makefile": "app:\n\tcargo build --release --workspace --all-targets\n"}),
         ["release-build"]),
        ("a release build of another package",
         tree(src=forbid, extra={"Makefile": "app:\n\tcargo build --release -p sorello-app\n"}), ["release-build"]),
        ("a release build of the app and a developer executable",
         tree(src=forbid, extra={"Makefile": "app:\n\tcargo build --release -p sorello -p sorello-sim\n"}),
         ["release-build"]),
        ("a release build of the app and another package by its long name",
         tree(src=forbid, extra={"Makefile": "app:\n\tcargo build --release --package=sorello --package sorello-app\n"}),
         ["release-build"]),
        ("a release build with a feature",
         tree(src=forbid, extra={"Makefile": "app:\n\tcargo build --release -p sorello --features x\n"}),
         ["release-build"]),
        ("no release build line", tree(src=forbid, extra={"Makefile": "check:\n\tcargo test\n"}), ["release-build"]),
        ("simulated for the app's own tests", tree(crate="sorello-app", src=forbid,
                                                   cargo='[features]\nsimulated = []\n[dev-dependencies]\n'
                                                         'sorello-app = { path = ".", features = ["simulated"] }'), []),
        ("simulated in a developer executable", tree(crate="sorello-sim", path="src/main.rs", src=forbid,
                                                     cargo='[dependencies]\nsorello-app = { path = "x", features = '
                                                           '["simulated"] }'), []),
        ("simulated in the shipped executable", tree(crate="sorello", path="src/main.rs", src=forbid,
                                                     cargo='[dependencies]\nsorello-app = { path = "x", features = '
                                                           '["simulated"] }'), ["simulated"]),
        ("simulated in a library", tree(crate="sorello-ui", src=forbid,
                                        cargo='[dependencies]\nsorello-app = { path = "x", features = '
                                              '["simulated"] }'), ["simulated", "ui-knows"]),
        ("the app turning simulated on by default", tree(crate="sorello-app", src=forbid,
                                                         cargo='[features]\nsimulated = []\ndefault = ["simulated"]'),
         ["simulated"]),
        ("a feature implying simulated", tree(crate="sorello", path="src/main.rs", src=forbid,
                                              cargo='[dependencies]\napp = { package = "sorello-app", path = "x" }\n'
                                                    '[features]\nfake = ["app/simulated"]'), ["simulated"]),
        ("simulated in the workspace's dependencies",
         tree(src=forbid, extra={"Cargo.toml": '[workspace.dependencies]\nsorello-app = { path = "x", features = '
                                               '["simulated"] }'}), ["simulated"]),
        ("a sharing violation outside sorello-files",
         tree(crate="sorello-persistence", src=forbid + "const SHARING_VIOLATION: i32 = 32;"), ["file-policy"]),
        ("a temporary file's name outside sorello-files",
         tree(crate="sorello-persistence", src=forbid + 'fn f(n: &str) -> String { format!(".{n}.tmp") }'),
         ["file-policy"]),
        ("a temporary file named in a comment", tree(crate="sorello-persistence",
                                                     src=forbid + '// sorello-files writes ".x.tmp" files'), []),
        ("file policy in sorello-files", tree(crate="sorello-files", src=forbid + "const LOCK_VIOLATION: i32 = 33;\n"
                                              'fn f(n: &str) -> String { format!(".{n}.tmp") }'), []),
        ("Rune in the app", tree(crate="sorello-app", src=forbid, cargo='[dependencies]\nrune = "1"'), []),
        ("Rune in a developer executable", tree(crate="sorello-sim", path="src/main.rs", src=forbid,
                                                cargo='[dependencies]\nrune = "1"'), []),
        ("a print in a developer executable", tree(crate="sorello-sim", path="src/main.rs",
                                                   src=forbid + 'fn main() { println!("x"); }'), []),
        ("a print in the app", tree(crate="sorello-app", src=forbid + 'fn f() { eprintln!("x"); }'), ["print"]),
        ("the debug sink's print under cfg(debug_assertions)",
         tree(crate="sorello-app", path="src/windows/diagnostics.rs",
              src="#[cfg(debug_assertions)]\nfn f(e: &dyn Debug) {\n    use std::io::Write as _;\n"
                  '    let _ = std::io::stderr().lock().write_all(b"x");\n    eprintln!("{e:?}");\n}\n'
                  "pub fn sink() -> Diagnostics {\n    #[cfg(debug_assertions)]\n    {\n        Diagnostics::new(f)\n"
                  "    }\n    #[cfg(not(debug_assertions))]\n    {\n        Diagnostics::silent()\n    }\n}\n",
              extra={"crates/sorello-app/src/lib.rs": forbid}), []),
        ("the debug sink's print without the cfg",
         tree(crate="sorello-app", path="src/windows/diagnostics.rs", src='fn f() { eprintln!("x"); }',
              extra={"crates/sorello-app/src/lib.rs": forbid}), ["print"]),
        ("the debug sink's print in a release build",
         tree(crate="sorello-app", path="src/windows/diagnostics.rs",
              src="#[cfg(not(debug_assertions))]\nfn f() { std::io::stderr(); }",
              extra={"crates/sorello-app/src/lib.rs": forbid}), ["print"]),
        ("the debug sink's print under a cfg that names debug_assertions among others",
         tree(crate="sorello-app", path="src/windows/diagnostics.rs",
              src='#[cfg(any(debug_assertions, windows))]\nfn f() { eprintln!("x"); }',
              extra={"crates/sorello-app/src/lib.rs": forbid}), ["print"]),
        ("a print under cfg(debug_assertions) elsewhere in the app",
         tree(crate="sorello-app", path="src/windows/run.rs", src='#[cfg(debug_assertions)]\nfn f() { eprintln!("x"); }',
              extra={"crates/sorello-app/src/lib.rs": forbid}), ["print"]),
        ("a print under cfg(debug_assertions) in another shipped crate",
         tree(crate="sorello-win-shell", path="src/diagnostics.rs",
              src='#[cfg(debug_assertions)]\nfn f() { eprintln!("x"); }',
              extra={"crates/sorello-win-shell/src/lib.rs": forbid}), ["print"]),
        ("the shipped executable reaching a developer executable",
         tree(crate="sorello", path="src/main.rs", src=forbid,
              cargo='[dependencies]\nsorello-sim = { path = "x" }'), ["never-packaged"]),
        ("a sink in the shipped graph that writes a file",
         dict(tree(crate="sorello", path="src/main.rs", src=forbid,
                   cargo='[dependencies]\nsorello-app = { path = "x" }'),
              **{"crates/sorello-app/Cargo.toml": manifest % ("sorello-app", ""),
                 "crates/sorello-app/src/lib.rs": forbid + "fn d() -> Diagnostics { Diagnostics::new(|e| { "
                                                           "std::fs::write(\"d.log\", format!(\"{e:?}\")).ok(); }) }"}),
         ["shipped-diagnostics"]),
        ("a sink in the shipped graph that drops events",
         dict(tree(crate="sorello", path="src/main.rs", src=forbid,
                   cargo='[dependencies]\nsorello-app = { path = "x" }'),
              **{"crates/sorello-app/Cargo.toml": manifest % ("sorello-app", ""),
                 "crates/sorello-app/src/lib.rs": forbid + "fn d() -> Diagnostics { Diagnostics::silent() }"}), []),
        ("a developer executable's sink that writes a file",
         tree(crate="sorello-sim", path="src/main.rs",
              src=forbid + "fn d() -> Diagnostics { Diagnostics::new(|e| { std::fs::write(\"d\", \"x\").ok(); }) }"),
         []),
    ]

    event = "use sorello_core::DiagnosticEvent;\n"
    events = [
        ("integers, bools, durations and options", "#[derive(Clone, Copy)]\npub enum E { A { n: u32, b: bool }, "
         "B(Option<std::time::Duration>), C }\nimpl DiagnosticEvent for E {}", []),
        ("a nested workspace enum", "pub enum E { A(Kind) }\npub enum Kind { X, Y = 3 }\n"
                                    "impl DiagnosticEvent for E {}", []),
        ("a struct with named fields", "pub struct E { #[allow(x)] pub code: i32, kind: Option<Kind> }\n"
                                       "pub enum Kind { X }\nimpl sorello_core::DiagnosticEvent for E {}", []),
        ("a static str", "pub enum E { A(&'static str) }\nimpl DiagnosticEvent for E {}", ["diagnostic-fields"]),
        ("a char", "pub struct E { c: char }\nimpl DiagnosticEvent for E {}", ["diagnostic-fields"]),
        ("an array", "pub struct E { c: [u8; 16] }\nimpl DiagnosticEvent for E {}", ["diagnostic-fields"]),
        ("a tuple", "pub enum E { A((u8, u8)) }\nimpl DiagnosticEvent for E {}", ["diagnostic-fields"]),
        ("a float", "pub enum E { A(f32) }\nimpl DiagnosticEvent for E {}", ["diagnostic-fields"]),
        ("text two types down", "pub enum E { A(Outer) }\npub struct Outer { inner: Inner }\n"
                                "pub struct Inner(&'static str);\nimpl DiagnosticEvent for E {}",
         ["diagnostic-fields"]),
        ("a generic event", "pub struct E<T> { t: T }\nimpl<T: Copy> DiagnosticEvent for E<T> {}",
         ["diagnostic-fields"]),
        ("PhantomData", "pub struct E { p: std::marker::PhantomData<u8> }\nimpl DiagnosticEvent for E {}",
         ["diagnostic-fields"]),
        ("a type from outside", "pub struct E { p: NonZeroU8 }\nimpl DiagnosticEvent for E {}",
         ["diagnostic-fields"]),
        ("an alias to text", "pub type Name = &'static str;\npub enum E { A(Name) }\nimpl DiagnosticEvent for E {}",
         ["diagnostic-fields"]),
        ("a function pointer", "pub struct E { f: fn() -> u8 }\nimpl DiagnosticEvent for E {}",
         ["diagnostic-fields"]),
    ]
    for what, src, expected in events:
        cases.append(("event: " + what, tree(crate="sorello-model", src=forbid + event + src), expected))
    # A type in another file of the crate, and a core type named by path.
    cases.append(("event: a type in another file",
                  tree(crate="sorello-win-capture", path="src/diagnostic.rs",
                       src="pub enum E { A(OpenError) }\nimpl DiagnosticEvent for E {}",
                       extra={"crates/sorello-win-capture/src/format.rs": "pub enum OpenError { Code(&'static str) }"}),
                  ["diagnostic-fields"]))
    cases.append(("event: a core type by path",
                  dict(tree(crate="sorello-model", src=forbid + "pub enum E { A(sorello_core::DictationId) }\n"
                                                               "impl DiagnosticEvent for E {}"),
                       **{"crates/sorello-core/Cargo.toml": manifest % ("sorello-core", ""),
                          "crates/sorello-core/src/lib.rs": forbid + "pub struct DictationId(u64);"}), []))

    failures = 0
    for what, files, expected in cases:
        got = keys(files)
        if got != sorted(expected):
            failures += 1
            print("check-rules self-test: %s: got %s, expected %s" % (what, got, sorted(expected)), file=sys.stderr)
            for key, place in lint(files):
                print("    %s: %s" % (key, place), file=sys.stderr)
    # Every rule has at least one case that breaks it.
    shown = {key for _, _, expected in cases for key in expected}
    for key in RULES:
        if key not in shown:
            failures += 1
            print("check-rules self-test: no case breaks the rule %r" % key, file=sys.stderr)
    # A violation is reported on its own line.
    places = [place for _, place in lint(tree(src=forbid + "\n\nfn f() {\n    todo!()\n}\n"))]
    if places != ["crates/sorello-text/src/lib.rs:5: todo!()"]:
        failures += 1
        print("check-rules self-test: wrong place for a violation: %r" % places, file=sys.stderr)
    if not failures:
        print("check-rules self-test: %d cases, every rule shown to fail" % len(cases))
    return failures


def main():
    if "--self-test" in sys.argv:
        return 1 if self_test() else 0
    root = os.path.dirname(HERE)
    if "--root" in sys.argv:
        root = sys.argv[sys.argv.index("--root") + 1]
    problems = lint(read_tree(root))
    report(problems)
    if not problems:
        print("check-rules: %d rules hold" % len(RULES))
    return 1 if problems else 0


if __name__ == "__main__":
    sys.exit(main())

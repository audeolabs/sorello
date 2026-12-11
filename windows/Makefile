# Sorello for Windows: everyday commands. Run `make -C windows <target>` from the repository root, or `make <target>`
# here. README.md says what each target needs and what cannot be checked on a Mac.
.DEFAULT_GOAL := help
.PHONY: help check rules fmt clippy test pins notices-check notices snapshots sim app toolchain clean

CARGO ?= cargo
WINDOWS_TARGETS := aarch64-pc-windows-gnullvm x86_64-pc-windows-gnullvm
TARGET_DIR = $(or $(CARGO_TARGET_DIR),target)

# dev (the default) or release, the two identities (ruling W3). The executable's name is sorello-win-shell's
# `Identity::executable_name`; scripts/check-exe.py reads it back from the built file and refuses a mismatch.
CHANNEL ?= dev
ifeq ($(CHANNEL),release)
export SORELLO_CHANNEL := release
EXE_NAME := Sorello.exe
else ifeq ($(CHANNEL),dev)
unexport SORELLO_CHANNEL
EXE_NAME := Sorello Dev.exe
else
$(error CHANNEL must be dev or release)
endif

# The llvm-mingw folder (README.md, "Setting up"). Every cross-compile setting comes from it, so no path of anyone's
# machine is in the repository (ruling B6). Windows executables link the C runtime's startup code and the unwinder
# statically (ruling B5). The x86-64 build is for the baseline instruction set (ruling E17): no CPU flags here.
LLVM_MINGW ?=
MINGW_BIN = $(LLVM_MINGW)/bin
WINDOWS_RUSTFLAGS = -Cdlltool=$(MINGW_BIN)/llvm-dlltool -Ctarget-feature=+crt-static
cross_env = LLVM_MINGW="$(LLVM_MINGW)" \
	CARGO_TARGET_AARCH64_PC_WINDOWS_GNULLVM_LINKER="$(MINGW_BIN)/aarch64-w64-mingw32-clang" \
	CARGO_TARGET_AARCH64_PC_WINDOWS_GNULLVM_RUSTFLAGS="$(WINDOWS_RUSTFLAGS)" \
	CARGO_TARGET_X86_64_PC_WINDOWS_GNULLVM_LINKER="$(MINGW_BIN)/x86_64-w64-mingw32-clang" \
	CARGO_TARGET_X86_64_PC_WINDOWS_GNULLVM_RUSTFLAGS="$(WINDOWS_RUSTFLAGS)" \
	CC_aarch64_pc_windows_gnullvm="$(MINGW_BIN)/aarch64-w64-mingw32-clang" \
	AR_aarch64_pc_windows_gnullvm="$(MINGW_BIN)/llvm-ar" \
	CC_x86_64_pc_windows_gnullvm="$(MINGW_BIN)/x86_64-w64-mingw32-clang" \
	AR_x86_64_pc_windows_gnullvm="$(MINGW_BIN)/llvm-ar"

help:
	@echo "make check      rule checks, formatting, clippy for the Mac and both Windows targets, every test on the"
	@echo "                Mac, Rune's pins and the notices. Needs LLVM_MINGW; no model, no network once fetched."
	@echo "                SORELLO_MODEL_DIR and SORELLO_GOLDEN_DIR add the tests that need the model or golden data."
	@echo "make snapshots  every pill state and screen as PNG files in build/snapshots"
	@echo "make sim        the app on the Mac over the simulated platform (README: sorello-sim); never built by"
	@echo "                make app. SIM_ARGS go to it."
	@echo "make app        build/<target>/$(EXE_NAME) for ARM64 and x64, with its resources and ThirdPartyNotices.md."
	@echo "                CHANNEL=release builds Sorello.exe. Needs LLVM_MINGW."
	@echo "make notices    regenerate ThirdPartyNotices.md after a dependency changes"
	@echo "make clean      remove build/ (Cargo's target directory is left alone)"

# What every change must pass.
check: rules fmt clippy test pins notices-check

rules:
	./scripts/check-rules.sh

fmt:
	$(CARGO) fmt --all --check

clippy: toolchain
	$(CARGO) clippy --workspace --all-targets -- -D warnings
	@# Both targets are checked even when the first fails, so one run shows everything.
	@status=0; for target in $(WINDOWS_TARGETS); do \
		echo "clippy for $$target"; \
		$(cross_env) $(CARGO) clippy --workspace --all-targets --target $$target -- -D warnings || status=1; \
	done; exit $$status

# Every test on the Mac. Without the model and golden data this takes minutes; a test that needs them says it was
# skipped. With both folders given, the golden pass follows: in release, because debug builds skip the engine's long
# clips and its scalar-against-NEON comparison, and with SORELLO_REQUIRE_GOLDEN=1, so a test that cannot find its
# data fails instead of skipping. GOLDEN_PACKAGES are the crates it covers.
GOLDEN_PACKAGES ?= -p sorello-kernels -p sorello-engine
test:
	$(CARGO) test --workspace
	@if [ -n "$$SORELLO_MODEL_DIR" ] && [ -n "$$SORELLO_GOLDEN_DIR" ]; then \
		echo "the golden pass, in release: $(GOLDEN_PACKAGES)"; \
		SORELLO_REQUIRE_GOLDEN=1 $(CARGO) test --release $(GOLDEN_PACKAGES); \
	else \
		echo "SKIPPED: the model and golden-data proof, which needs both SORELLO_MODEL_DIR" \
			"($${SORELLO_MODEL_DIR:-not set}) and SORELLO_GOLDEN_DIR ($${SORELLO_GOLDEN_DIR:-not set})"; \
	fi

# Every Rune line names one URL and revision, and the workspace patches exactly Rune's list (ruling B4).
pins:
	python3 -I scripts/check-rune-pins.py

notices-check:
	python3 -I scripts/notices.py --check

notices:
	python3 -I scripts/notices.py

# The snapshots executable renders on the Mac's GPU with the views the app draws.
snapshots:
	$(CARGO) run --manifest-path crates/sorello-snapshots/Cargo.toml -- --out build/snapshots

# The app on the Mac over the simulated platform: no Windows, no real microphone, clipboard or keyboard hook.
# SIM_ARGS go to it (README: sorello-sim).
sim:
	$(CARGO) run -p sorello-sim -- $(SIM_ARGS)

# Only the executable is built, by name, so no test-only feature can reach it (check-rules, rule T): never add
# --all-targets, --tests, --benches, --examples or --workspace here.
app: toolchain notices-check
	@set -e; for target in $(WINDOWS_TARGETS); do \
		echo "building $(EXE_NAME) for $$target"; \
		$(cross_env) $(CARGO) build --release --locked -p sorello --target $$target; \
		mkdir -p "build/$$target"; \
		cp "$(TARGET_DIR)/$$target/release/sorello.exe" "build/$$target/$(EXE_NAME)"; \
		cp ThirdPartyNotices.md "build/$$target/"; \
		cp "$$(rustc --print sysroot)/share/doc/rust/COPYRIGHT-library.html" \
			"build/$$target/RustStandardLibraryNotices.html"; \
		LLVM_MINGW="$(LLVM_MINGW)" python3 -I scripts/check-exe.py "build/$$target/$(EXE_NAME)"; \
	done

# The cross-compile setup, checked before anything is built with it.
toolchain:
	@if [ -z "$(LLVM_MINGW)" ]; then \
		echo "LLVM_MINGW is not set. It names the llvm-mingw folder: README.md, \"Setting up\"." >&2; exit 1; fi
	@case "$(LLVM_MINGW)" in *" "*) echo "LLVM_MINGW must not contain a space (Cargo splits its flags on spaces)." >&2; \
		exit 1;; esac
	@for tool in aarch64-w64-mingw32-clang x86_64-w64-mingw32-clang aarch64-w64-mingw32-windres \
		x86_64-w64-mingw32-windres llvm-dlltool llvm-ar llvm-readobj llvm-objdump; do \
		[ -x "$(MINGW_BIN)/$$tool" ] || { echo "$(MINGW_BIN)/$$tool is missing: is LLVM_MINGW the llvm-mingw folder?" >&2; \
		exit 1; }; done
	@if [ -n "$$RUSTFLAGS$$CARGO_ENCODED_RUSTFLAGS" ]; then \
		echo "RUSTFLAGS is set; it would replace the Windows flags (static runtime, dlltool). Unset it." >&2; exit 1; fi
	@installed=$$(rustup target list --installed); for target in $(WINDOWS_TARGETS); do \
		echo "$$installed" | grep -qx "$$target" || rustup target add "$$target"; done

clean:
	rm -rf build

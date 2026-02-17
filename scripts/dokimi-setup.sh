#!/usr/bin/env bash
set -euo pipefail

# Dokimi Goose Fork — Developer Setup
# Installs all prerequisites for building and developing on macOS/Linux.
# Usage: ./scripts/dokimi-setup.sh

RED='\033[0;31m'
GREEN='\033[0;32m'
YELLOW='\033[1;33m'
NC='\033[0m'

info()  { echo -e "${GREEN}[+]${NC} $1"; }
warn()  { echo -e "${YELLOW}[!]${NC} $1"; }
fail()  { echo -e "${RED}[x]${NC} $1"; exit 1; }

REPO_ROOT="$(cd "$(dirname "$0")/.." && pwd)"

# ── 1. Detect OS ──
OS="$(uname -s)"
case "$OS" in
  Darwin) PLATFORM="macos" ;;
  Linux)  PLATFORM="linux" ;;
  *)      fail "Unsupported OS: $OS. Only macOS and Linux are supported." ;;
esac
info "Detected platform: $PLATFORM"

# ── 2. System dependencies ──
if [ "$PLATFORM" = "macos" ]; then
  if ! xcode-select -p &>/dev/null; then
    info "Installing Xcode Command Line Tools..."
    xcode-select --install
    warn "Please complete the Xcode CLT installation, then re-run this script."
    exit 0
  fi
  info "Xcode CLT: installed"
elif [ "$PLATFORM" = "linux" ]; then
  if command -v apt-get &>/dev/null; then
    info "Installing system packages (apt)..."
    sudo apt-get update -qq
    sudo apt-get install -y -qq \
      build-essential libxcb1-dev libxcb-util-dev protobuf-compiler \
      libdbus-1-dev pkg-config libssl-dev git curl ca-certificates
  elif command -v dnf &>/dev/null; then
    info "Installing system packages (dnf)..."
    sudo dnf install -y gcc gcc-c++ make libxcb-devel protobuf-devel \
      dbus-devel openssl-devel git curl
  elif command -v pacman &>/dev/null; then
    info "Installing system packages (pacman)..."
    sudo pacman -S --needed --noconfirm base-devel protobuf libxcb
  else
    warn "Unknown package manager. Install manually: build-essential, protobuf-compiler, libxcb-dev"
  fi
fi

# ── 3. Rust toolchain ──
if command -v rustup &>/dev/null; then
  info "Rust (rustup): installed"
  RUST_VERSION=$(sed -n 's/^channel *= *"\([^"]*\)"/\1/p' "$REPO_ROOT/rust-toolchain.toml" 2>/dev/null || echo "1.92")
  info "Ensuring Rust $RUST_VERSION toolchain..."
  rustup toolchain install "$RUST_VERSION"
  rustup default "$RUST_VERSION"
elif [ -d "$HOME/.rustup/toolchains" ]; then
  TOOLCHAIN=$(ls "$HOME/.rustup/toolchains/" | head -1)
  if [ -n "$TOOLCHAIN" ]; then
    TOOLCHAIN_BIN="$HOME/.rustup/toolchains/$TOOLCHAIN/bin"
    if [ -x "$TOOLCHAIN_BIN/cargo" ]; then
      info "Rust toolchain found at $TOOLCHAIN_BIN (no rustup shims)"
      if ! grep -q "$TOOLCHAIN_BIN" "$HOME/.zshrc" 2>/dev/null && \
         ! grep -q "$TOOLCHAIN_BIN" "$HOME/.bashrc" 2>/dev/null; then
        SHELL_RC="$HOME/.zshrc"
        [ -f "$HOME/.bashrc" ] && ! [ -f "$HOME/.zshrc" ] && SHELL_RC="$HOME/.bashrc"
        echo "" >> "$SHELL_RC"
        echo "# Rust toolchain (added by dokimi-setup)" >> "$SHELL_RC"
        echo "export PATH=\"$TOOLCHAIN_BIN:\$PATH\"" >> "$SHELL_RC"
        info "Added Rust to PATH in $SHELL_RC"
      fi
    fi
  fi
else
  info "Installing Rust via rustup..."
  curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y
  source "$HOME/.cargo/env"
  RUST_VERSION=$(sed -n 's/^channel *= *"\([^"]*\)"/\1/p' "$REPO_ROOT/rust-toolchain.toml" 2>/dev/null || echo "1.92")
  rustup toolchain install "$RUST_VERSION"
  rustup default "$RUST_VERSION"
fi

# ── 4. Hermit (project tool manager) ──
if [ -x "$REPO_ROOT/bin/hermit" ]; then
  info "Activating Hermit (manages just, protoc, node)..."
  eval "$("$REPO_ROOT/bin/hermit" env)"
  info "Hermit tools: just=$(just --version 2>/dev/null || echo 'N/A'), protoc=$(protoc --version 2>/dev/null || echo 'N/A'), node=$(node --version 2>/dev/null || echo 'N/A')"
else
  warn "Hermit not found. Install just, protoc, and node manually."
  # Fallback: check individual tools
  command -v just &>/dev/null || warn "Missing: just (install via 'cargo install just')"
  command -v protoc &>/dev/null || warn "Missing: protoc (install via package manager)"
  command -v node &>/dev/null || warn "Missing: node (install via nvm or package manager)"
fi

# ── 5. Verify build ──
info "Verifying cargo build..."
export PATH="$HOME/.rustup/toolchains/$(ls "$HOME/.rustup/toolchains/" | head -1)/bin:$PATH" 2>/dev/null || true
if cargo check -p goose-mcp 2>/dev/null; then
  info "cargo check: passed"
else
  warn "cargo check failed — check Rust toolchain setup"
fi

# ── 6. Summary ──
echo ""
echo -e "${GREEN}Setup complete!${NC}"
echo ""
echo "Next steps:"
echo "  1. Activate Hermit:  source ./bin/activate-hermit"
echo "  2. Build:            cargo build --release -p goose-cli"
echo "  3. Run tests:        cargo test -p goose-mcp dokimi"
echo "  4. Lint:             cargo clippy --all-targets -- -D warnings"
echo ""
echo "See DOKIMI.md for full documentation."

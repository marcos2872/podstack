# SPDX-License-Identifier: GPL-3.0-or-later
# Makefile de desenvolvimento do porte Rust + GPUI do PodStack.
# Limites de hardware (4 cores / ~11 GiB): build enxuto por padrão.

SHELL := /bin/sh
.DEFAULT_GOAL := help

# --- Ambiente do Cargo (exportado para todos os filhos) ---------------------
CARGO_BUILD_JOBS ?= 2
CARGO_PROFILE_DEV_DEBUG ?= 0
CARGO_TARGET_DIR ?= $(CURDIR)/target
export CARGO_BUILD_JOBS CARGO_PROFILE_DEV_DEBUG CARGO_TARGET_DIR

BIN_DIR := $(abspath $(CARGO_TARGET_DIR))/debug
DAEMON_LOG := $(BIN_DIR)/podstackd.log

# --- Sockets (defaults espelham crates/podstack-core/src/paths.rs) ----------
# XDG_RUNTIME_DIR/podstack/{control,agent}.sock, com fallback
# /tmp/podstack-$USER/podstack/...; respeita os overrides PODSTACK_* do ambiente.
XDG_RUNTIME_DIR ?= /tmp/podstack-$(or $(USER),user)
RUNTIME_DIR := $(if $(strip $(XDG_RUNTIME_DIR)),$(XDG_RUNTIME_DIR),/tmp/podstack-$(or $(USER),user))
CONTROL_SOCKET ?= $(if $(PODSTACK_CONTROL_SOCKET),$(PODSTACK_CONTROL_SOCKET),$(if $(PODSTACK_SOCKET),$(PODSTACK_SOCKET),$(RUNTIME_DIR)/podstack/control.sock))
AGENT_SOCKET ?= $(if $(PODSTACK_AGENT_SOCKET),$(PODSTACK_AGENT_SOCKET),$(RUNTIME_DIR)/podstack/agent.sock)

# --- Argumentos auxiliares ---------------------------------------------------
# Os overrides PODSTACK_*_SOCKET são aplicados apenas nas receitas de
# daemon/cli/run (não globalmente), para não interferir em cargo test/check.
ARGS ?=
PODSTACK_SKIP_BUILD ?=

.PHONY: help build build-core daemon cli run test test-gui check check-gui clean

help:
	@printf '%s\n' \
	  'PodStack (Rust + GPUI) — alvos:' \
	  '  make run              compila e roda podstack-gui (sobe/reusa podstackd)' \
	  '  make build            compila podstackd, podstack e podstack-gui' \
	  '  make build-core       compila sem a GUI (podstackd + podstack)' \
	  '  make daemon           roda podstackd em foreground' \
	  '  make cli ARGS="..."   executa o binário podstack com os sockets do Makefile' \
	  '  make test             testes sem a GUI (--test-threads=2)' \
	  '  make test-gui         testes da biblioteca podstack-gui' \
	  '  make check            cargo fmt --check + check + clippy (sem GUI)' \
	  '  make check-gui        cargo check do podstack-gui' \
	  '  make clean            cargo clean (respeita CARGO_TARGET_DIR)' \
	  '  make help             esta ajuda' \
	  '' \
	  'Variáveis: CARGO_BUILD_JOBS=2 CARGO_PROFILE_DEV_DEBUG=0 CARGO_TARGET_DIR=$(CARGO_TARGET_DIR)' \
	  '  CONTROL_SOCKET=$(CONTROL_SOCKET)' \
	  '  AGENT_SOCKET=$(AGENT_SOCKET)' \
	  '  PODSTACK_SKIP_BUILD=1 pula o build em make run' \
	  '  ARGS="..." argumentos extras para cli/run'

build:
	cargo build -p podstack-daemon -p podstack -p podstack-gui

build-core:
	cargo build -p podstack-daemon -p podstack

daemon:
	@mkdir -p "$$(dirname "$(CONTROL_SOCKET)")" "$$(dirname "$(AGENT_SOCKET)")"; \
	exec env PODSTACK_CONTROL_SOCKET="$(CONTROL_SOCKET)" PODSTACK_AGENT_SOCKET="$(AGENT_SOCKET)" PODSTACK_SOCKET="$(CONTROL_SOCKET)" "$(BIN_DIR)/podstackd" --socket "$(CONTROL_SOCKET)" --agent-socket "$(AGENT_SOCKET)"

cli:
	@env PODSTACK_CONTROL_SOCKET="$(CONTROL_SOCKET)" PODSTACK_AGENT_SOCKET="$(AGENT_SOCKET)" PODSTACK_SOCKET="$(CONTROL_SOCKET)" "$(BIN_DIR)/podstack" $(ARGS)

run: $(if $(filter 1,$(PODSTACK_SKIP_BUILD)),,build)
	@set -u; \
	PODSTACK_CONTROL_SOCKET="$(CONTROL_SOCKET)"; \
	PODSTACK_AGENT_SOCKET="$(AGENT_SOCKET)"; \
	PODSTACK_SOCKET="$(CONTROL_SOCKET)"; \
	export PODSTACK_CONTROL_SOCKET PODSTACK_AGENT_SOCKET PODSTACK_SOCKET; \
	daemon_pid=""; \
	daemon_pgid=""; \
	cleanup() { \
	  if [ -n "$$daemon_pid" ]; then \
	    if [ -n "$$daemon_pgid" ]; then \
	      kill -TERM -- "-$$daemon_pid" 2>/dev/null || kill -TERM "$$daemon_pid" 2>/dev/null || true; \
	    else \
	      kill -TERM "$$daemon_pid" 2>/dev/null || true; \
	    fi; \
	    wait "$$daemon_pid" 2>/dev/null || true; \
	  fi; \
	}; \
	trap cleanup EXIT INT TERM; \
	if [ ! -x "$(BIN_DIR)/podstack-gui" ]; then \
	  echo "make run: $(BIN_DIR)/podstack-gui não encontrado; rode 'make build' (ou remova PODSTACK_SKIP_BUILD=1)" >&2; \
	  exit 1; \
	fi; \
	if ! "$(BIN_DIR)/podstack" --socket "$(CONTROL_SOCKET)" system status --json >/dev/null 2>&1; then \
	  mkdir -p "$$(dirname "$(CONTROL_SOCKET)")" "$$(dirname "$(AGENT_SOCKET)")"; \
	  echo "make run: iniciando podstackd em $(CONTROL_SOCKET)"; \
	  if command -v setsid >/dev/null 2>&1; then \
	    setsid "$(BIN_DIR)/podstackd" --socket "$(CONTROL_SOCKET)" --agent-socket "$(AGENT_SOCKET)" >"$(DAEMON_LOG)" 2>&1 & \
	    daemon_pid=$$!; daemon_pgid=1; \
	  else \
	    "$(BIN_DIR)/podstackd" --socket "$(CONTROL_SOCKET)" --agent-socket "$(AGENT_SOCKET)" >"$(DAEMON_LOG)" 2>&1 & \
	    daemon_pid=$$!; \
	  fi; \
	  ready=0; i=0; \
	  while [ "$$i" -lt 50 ]; do \
	    if "$(BIN_DIR)/podstack" --socket "$(CONTROL_SOCKET)" system status --json >/dev/null 2>&1; then \
	      ready=1; break; \
	    fi; \
	    if ! kill -0 "$$daemon_pid" 2>/dev/null; then break; fi; \
	    sleep 0.1; i=$$((i + 1)); \
	  done; \
	  if [ "$$ready" -ne 1 ]; then \
	    echo "make run: podstackd não ficou pronto em $(CONTROL_SOCKET)" >&2; \
	    if [ -s "$(DAEMON_LOG)" ]; then tail -n 20 "$(DAEMON_LOG)" >&2; fi; \
	    exit 1; \
	  fi; \
	else \
	  echo "make run: reutilizando daemon existente em $(CONTROL_SOCKET)"; \
	fi; \
	"$(BIN_DIR)/podstack-gui" $(ARGS); \
	rc=$$?; \
	if [ "$$rc" -ne 0 ]; then \
	  echo "make run: podstack-gui falhou (código $$rc)" >&2; \
	  exit "$$rc"; \
	fi

test:
	cargo test --workspace --exclude podstack-gui -- --test-threads=2

test-gui:
	cargo test -p podstack-gui --lib

check:
	cargo fmt --all -- --check
	cargo check --workspace --exclude podstack-gui --all-targets
	cargo clippy --workspace --exclude podstack-gui --all-targets -- -D warnings

check-gui:
	cargo check -p podstack-gui

clean:
	cargo clean

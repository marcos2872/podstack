# PodStack — Documentação

**PodStack** é o app desktop Linux em **Rust + GPUI** para gerenciar containers (Podman/Libpod), imagens, volumes, redes, pods, Compose e builds, além de máquinas virtuais Linux (QEMU/KVM), com camada agêntica: CLI completa, servidor **MCP stdio** e skill instalável.

> **Licença:** GPL-3.0-or-later.
> **Marca/clean-room:** PodStack é um projeto independente, sem afiliação com a Orbital Labs. Nenhum asset, ícone ou código proprietário do OrbStack, Docker ou Podman é reutilizado.

## Comece por

- [`port/README.md`](port/README.md) — índice executivo do porte Rust + GPUI, objetivos e decisões D1–D19b.
- [`port/09-workspace.md`](port/09-workspace.md) — crates do workspace, interfaces congeladas e build/testes com limites de hardware.
- [`port/10-engine.md`](port/10-engine.md) e [`port/11-machines.md`](port/11-machines.md) — contrato RPC implementado do engine e das VMs.
- [`port/12-cli.md`](port/12-cli.md) — CLI agent-first: gramática, flags, saída, exit codes e contextos.
- [`port/13-agentic.md`](port/13-agentic.md) — MCP, `agent.sock`, política, aprovação, auditoria e `podstack agent`.
- [`port/14-gui.md`](port/14-gui.md) e [`port/05-design-system.md`](port/05-design-system.md) — GUI GPUI, design system, telas, acessibilidade e i18n.
- [`port/15-validation.md`](port/15-validation.md) e [`port/16-visual-validation.md`](port/16-visual-validation.md) — validação funcional e visual/UX.
- [`port/audits/`](port/audits/) e [`port/reviews/`](port/reviews/) — auditorias e reviews do porte com resoluções.

## Estrutura de `docs/`

| Diretório | Conteúdo |
|---|---|
| [`port/`](port/) | Estudo, decisões, contrato implementado, validação e audits/reviews do porte Rust + GPUI (inclui inventários históricos do app anterior) |

Os documentos técnicos do app legado foram removidos junto com o código antigo.

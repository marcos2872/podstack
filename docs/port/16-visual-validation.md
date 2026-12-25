# 16 — Validação visual e de UX do app portado (Rust + GPUI)

> **Data:** 2026-12-24/25 · **Branch:** `feat/rust-gpui-port` · **App:** `target/debug/podstack-gui`
> (GPUI 0.3.0, backends Wayland+X11) · **Evidência reunião das auditorias estáticas e da revisão
> visual das capturas reais.** Nenhum código-fonte foi alterado nesta etapa.
>
> **Estado:** base visual sólida — direção "console de bancada" cumprida —, porém há defeitos de
> acabamento/estado que impedem considerar o V1 pronto para release sem correções (P0/P1 abaixo).
>
> **Como foi capturado:** harness hermético em `/tmp/uiux-shots.Hdx2ji` (22 PNGs + `index.md` +
> `mock_server.py` + `xdo.py`), GUI real apontando `PODSTACK_CONTROL_SOCKET` para um backend JSON-RPC
> mock com dados realistas; input via XTest/X11 no Xwayland (`DISPLAY=:0`) e captura real por
> `niri msg action screenshot-window` (1280×736; compacto 1000×736). O alvo de teste não usou
> Podman nem dados do usuário. **As imagens ficam na pasta temporária e não são versionadas.**

## Relatórios desta rodada

| Arquivo | Papel |
|---|---|
| [`16a-uiux-static-audit.md`](16a-uiux-static-audit.md) | Auditoria estática de design system, tokens, componentes, telas e anti-padrões |
| [`16b-a11y-i18n-keyboard-audit.md`](16b-a11y-i18n-keyboard-audit.md) | Acessibilidade (AccessKit/contraste), teclado/atalhos, i18n e microcopy |
| [`16c-visual-review-core-a.md`](16c-visual-review-core-a.md) | Revisão visual: Início, Containers (visão geral/logs/stats), seleção/foco |
| [`16c-visual-review-core-b.md`](16c-visual-review-core-b.md) | Revisão visual: Imagens, Volumes, Redes, paleta, diálogo, janela estreita, tema claro |
| [`16d-visual-review-machines.md`](16d-visual-review-machines.md) | Revisão visual: Máquinas/Detalhe/Portas, F1, offline |
| [`16e-visual-review-agents-settings.md`](16e-visual-review-agents-settings.md) | Revisão visual: Agentes/Auditoria, Configurações, aprovação pendente |

## Capturas observadas (22)

`01-home`, `02-containers-overview`, `03-containers-logs`, `04-containers-stats`, `05-images`,
`06-volumes`, `07-networks`, `08-machines-lista`, `09-machine-detalhe`,
`09b-machine-detalhe-portas`, `10-agents-conexoes`, `11-agents-auditoria`,
`12-settings-aparencia`, `12b-settings-agentes-mcp`, `13-command-palette`, `14-shortcuts`,
`15-dialogo-novo`, `16-estado-offline`, `17-janela-estreita`, `18-tema-claro`,
`19-selecao-foco`, `20-aprovacao-pendente`.

**Ressalva de evidência:** `01-home.png` está com o modal de primeiro uso aberto (o `index.md` do
harness afirma o contrário). A Home atrás do scrim não foi avaliada visualmente; é preciso
recapturar após "Começar". Tema claro foi capturado apenas na Home; 960×600 exato não foi forçado
(o niri manteve altura 736 e só a largura foi reduzida para 1000).

## Avaliação geral

**Pontos fortes confirmados nas imagens:**
- Direção "console de bancada" coerente: fundo escuro em camadas, índigo só em ação/foco, ciano
  para "vivo", bordas finas, sem gradientes/hero; tipografia e mono nos dados funcionam.
- Densidade de 36 px e estrutura sidebar/lista/inspetor dão sensação de ferramenta, não de
  dashboard SaaS; ícones são sóbrios na maior parte da chrome.
- Badges de status combinam forma + rótulo (dot/ícone + texto) e a paleta de penumbra é legível.
- Telas de Agentes/Configurações têm boa hierarquia de consentimento; os cartões de política e a
  copy do modal de aprovação (Negar como foco inicial, countdown, "aprovar não é sandbox") estão
  acima da média.
- A paleta de comandos (`Ctrl+K`) e o diálogo "Novo container" têm anatomia, agrupamento e
  placeholders claros.
- Sem crashes, telas em branco ou logs de erro da GUI durante toda a sessão de captura.

**Rubricas Nielsen (0–4, por superfície):**

| Superfície | Nota | Banda |
|---|---:|---|
| Início + Containers/Logs/Stats + seleção | 25/40 (62%) | Razoável; acabamento e foco/lote a corrigir |
| Imagens/Volumes/Redes + paleta + diálogo + compacto + claro | 27/40 (68%) | Bom com ressalvas (geometria de tabela + compacto) |
| Máquinas/Detalhe/Portas + F1 + offline | 24/40 (60%) | Aceitável com problemas (estados de exceção) |
| Agentes/Auditoria + Configurações + aprovação | 24/40 (60%) | Aceitável com problemas (confiança/auditoria) |
| **Média ponderada aproximada** | **25/40 (62,5%)** | **Base sólida; corrigir P0/P1 antes de release** |

## Achados consolidados (priorizados)

Legenda: **[V]** verificado visualmente na captura · **[C]** confirmado no código · **[S]** suspeita
não observada em runtime. As referências de código estão nas linhas dos relatórios 16a–16e.

### P0 — confiança, fluxo quebrado ou funcionalidade inalcançável

| # | Achado | Sev. | Evidência | Correção sugerida |
|---|---|---|---|---|
| 1 | **Offline não é estado seguro:** banner estoura/corta à direita com erro cru, header e `+ Novo container` continuam ativos, status bar exibe "Agentes: acesso total" com daemon offline | Alta [V+C] | `16-estado-offline`; `patterns/banner.rs`, `views/mod.rs`, `views/home.rs`, status bar | Banner com wrap/ellipsis e mensagem acionável sem `os error 2`; desabilitar nav/ações de escrita; status de agentes "indisponível"; esconder contadores falsos |
| 2 | **Abas do inspetor transbordam:** 6ª aba `JSON` invisível em 360 px, sem scroll/fade; no compacto/drawer corta abas | Alta [V+C] | `02`, `03`, `04`, `17`, `19`; `components/tabs.rs`, `views/containers.rs` | `overflow_x_scroll` + fade + roving focus, ou mover `JSON` para `⋯`; altura/hit target mínimo |
| 3 | **Drawer/compacto quebrado:** em 1000 px o drawer cobre colunas sem ocultá-las; header vira `IM`; Imagens/Volumes/Redes não têm drawer <1100 px | Alta [V+C] | `17`; `views/containers.rs`, `views/{images,volumes,networks}.rs` | Descontar largura do drawer no cálculo `show_secondary`; replicar ramo drawer/`Esc` nas demais listas |
| 4 | **Cabeçalhos de tabela desalinhados** em Containers/Imagens/Volumes/Redes (todos os headers à direita, spacer 48 vs ícone 28, `ID`/`SUBNET` numéricos errados) | Alta [V+C] | `02`, `05`, `06`, `07`, `17`; `patterns/resource_list.rs`, views | Alinhar à direita só colunas numéricas; igualar largura da coluna de ações; revisar `numeric` por coluna |
| 5 | **Stats/Disco contraditórios:** card Disco exibe valor/percentual e também "Aguardando amostras…" (série `&[]`); Rede/Disco cortados no inspetor de 360 px; barra skeleton residual | Alta [V+C] | `04`, `09`, `19`; `views/containers.rs`, `views/machine_detail.rs`, `patterns/stat_card.rs` | Passar série ou suprimir placeholder quando há valor; reservar largura/empilhar valores; remover skeleton após carga |
| 6 | **F1 corta linhas atrás do footer**, sem scroll visível | Alta [V] | `14-shortcuts` | Corpo com `overflow_y_scroll`, footer fixo fora do scroll e indicador de rolagem |
| 7 | **Auditoria estrangulada:** inspetor vazio de 360 px sempre reservado reduz a tabela; HORA quebra em 2 linhas; AÇÃO trunca; negada/erro usam o mesmo vermelho e "permitida por você" usa verde | Alta [V+C] | `11-agents-auditoria`; `patterns/audit_log.rs`, `patterns/inspector.rs`, `views/agents.rs`, `format.rs` | Não renderizar inspetor sem seleção; alargar HORA/nowrap; distinguir Negada (warning/neutral) vs Erro (danger) e Permitida-por-você (accent); revisar `parse_audit_result` (`"denied"` antes de `"user"`) |
| 8 | **Ações destrutivas expostas/incorretas:** `Excluir…` inline entre 6 ações no detalhe da máquina; `⌫` vermelho permanente em todas as linhas; remoção oferecida para rede `padrão` e imagem em uso | Alta [V+C] | `05`, `06`, `07`, `08`, `09`, `09b`; views + `confirm_dialog.rs` | Agrupar secundárias em `⋯` (destrutiva por último); ações no hover/foco; bloquear/ocultar remoção de `is_default`/em uso com explicação |
| 9 | **Modal de aprovação corta o título** (`…remover u`) e duplica countdown (`1:50` + "expira em 1:50"); banner "sem perguntar" contradiz o modal real | Alta [V+C] | `20-aprovacao-pendente`, `10-agents-conexoes`; `patterns/approval_dialog.rs`, `views/settings_agents.rs` | Título com wrap/ellipsis e largura do card; countdown único; banner condicional a `trust_destructive` |
| 10 | **Configurações → Aparência duplicada:** Tema aparece 2× e expõe `appearance.density`/`appearance.reducedMotion` crus; densidade/reduzir movimento locais não persistem | Alta [V+C] | `12-settings-aparencia`; `views/settings.rs` | Excluir chaves `appearance.*` tratadas do schema genérico (como em Agentes); persistir via `settings.set`/daemon |
| 11 | **Teclado/foco estrutural:** `↓/↑` seleciona e esconde toolbar/filtros; `F6`/`Shift+F6` no-op; `Shift+F10`/menu por teclado ausente; modais sem foco preso/retorno; `Enter` não abre inspetor em Imagens/Volumes/Redes; foco 1 px sem offset; inputs sem cursor/IME/Ctrl+A | Alta [V+C] | `02`–`04`, `19`; `app.rs`, `components/*`, `selection.rs`, `views/mod.rs` | Setas só movem foco (Space/clique alternam seleção); implementar F6/Shift+F10/menu por setas/Enter; focus ring 2 px; trap/retorno de foco; edição completa em inputs |

### P1 — acabamento e consistência visível

| # | Achado | Sev. | Evidência | Correção |
|---|---|---|---|---|
| 12 | **Ações de linha sempre visíveis com glifos ambíguos** (`▶ ■ ≡ ⌘`), Ghost pinta quadrado escuro sobre linha selecionada; `⌘` para SSH e `⌫` para remover | Média [V+C] | `02`, `05`–`08`, `19`; `components/icon_button.rs`, views | Ações no hover/foco/seleção; Ghost transparente; SVGs 16 px (Lucide) em vez de glifos |
| 13 | **Overflows/clipping adicionais:** toolbar de logs estoura (Timestamps cortado, busca 107 px), logs cortam sem fade/scroll horizontal, porta `5432→5432` quebra linha, SSH truncado em `:22…`, ID `sha256:` vira `sha256:9…`, ID de rede em 3 linhas, coluna IMAGEM omitida em 1280 | Média [V+C] | `02`–`04`, `07`, `08`, `09b`, `17`; views + `format.rs` | Reorganizar toolbars em 2 linhas/ícones; fade/scroll; nowrap em portas/SSH; alargar colunas; `short_id` sem prefixo de algoritmo |
| 14 | **Contraste AA falha:** `text.muted` 4,17 no canvas claro / 4,12 overlay escuro / 3,73–3,82 em seleção; placeholder 4,39; foco/estados em componentes | Média [V+C] | `theme/tokens.rs`, `patterns/*`, `views/settings.rs`, `command_palette.rs` | Ajustar tokens (escurecer/clarear até ≥4,5:1 para texto e ≥3:1 para controles) e usar `text_secondary` onde a informação importa |
| 15 | **Copy/i18n:** pluralização "1 containers usam", "1 container(es)", "1 selecionados"; strings centrais em pt-BR hardcoded (sidebar, abas, paleta, auditoria, aprovações) com en-US incompleto; mistura "Up 6 hours"/"healthy"; termos técnicos crus | Média [V+C] | `05`, `06`, `17`, `10`, `11`; `patterns/sidebar.rs`, `app.rs`, `backend/view_models.rs`, `locales/*.json` | Chaves plurais corretas; envolver literais em `t!`; traduzir en-US; padronizar idioma e rótulos |
| 16 | **Estados falsos/ruído:** `first_run` reaparece sempre; skeleton permanente; `copied_key` nunca expira; `aria_busy` no-op; badge "Requer reinício" hardcoded no MCP; banner de acesso total contraditório | Média [V+C] | `01-home` (overlay), `12b`, `16a/16b`; `app.rs`, `components/skeleton.rs`, `views/settings_agents.rs`, `patterns/agents_overview.rs` | Persistir first-run; remover skeletons/estados residuais; derivar badges/estados do backend |
| 17 | **Paleta fora de contexto:** ações de container selecionado aparecem em Configurações; inspetor vazio genérico em Conexões/Auditoria | Média [V+C] | `13-command-palette`, `10`, `11`; `app.rs`, `patterns/inspector.rs` | Filtrar ações contextuais pela rota atual; inspetor só com seleção e copy contextual i18n |
| 18 | **Runtime/parsers:** `ResourceKind::MachineDetail` descarta snapshots/portas no load inicial; `short_id` engole hash; `parse_audit_result` testa `user` antes de `denied`; JSON/Copiar JSON sem redaction no cliente; erro cru `PODSTACK_*` em banner/toast | Média [V+C] | `09`, `09b`, `11`; `backend/backend.rs`, `backend/view_models.rs`, `views/containers.rs`, `views/mod.rs` | Separar `ResourceKind` por sub-recurso ou fila sem descarte; corrigir parsers; redigir antes de exibir/copiar; esconder código cru do banner |

### Pontos positivos (manter)

- Linguagem visual "console de bancada": dark-first coeso, ciano reservado a "vivo", tipografia e
  mono nos dados, densidade de ferramenta; tema claro aplica superfícies corretamente na Home.
- Estrutura AppShell/sidebar/lista/inspetor e paleta de comandos; diálogo de novo container com
  campos claros; confirmação de aprovação com Negar em foco e countdown; cartões de política MCP.
- Muitos estados vazios/erros têm texto próprio; status usa forma + rótulo; sem crashes/blank.

## Quick wins sugeridos (1–2 iterações)

1. Corrigir alinhamento de tabelas (`resource_list` + colunas `numeric`) e larguras de ações.
2. Abas do inspetor com scroll/fade e drawer efetivo em 1000 px; **não reservar inspetor vazio** em
   Agentes/Auditoria.
3. Offline: banner com wrap/ellipsis, nav/ações desabilitadas, status bar sem "acesso total".
4. Aparência: excluir `appearance.*` duplicadas e persistir densidade/reduced motion.
5. F1 com scroll + footer fixo; Stats/Disco sem placeholder contraditório; valores sem clipping.
6. Pluralização e strings hardcoded críticas; `short_id` sem `sha256:`; `parse_audit_result`.
7. Ghost transparente; ações de linha no hover/foco com SVG; remoção bloqueada para
   padrão/em uso; ações da máquina em `⋯`.
8. Modal de aprovação: título com wrap, countdown único, banner condicional.

## Refatorações maiores (fase seguinte)

- Virtualização de listas/logs/auditoria + eliminar re-render global 1 Hz.
- Gerenciador de foco/atalhos central (F6, Shift+F10, modais com trap, roving focus, `scroll_to_reveal`)
  e inputs com edição/IME completos.
- Correção ampla de contraste dos tokens (`text_muted`, placeholders, seleção) nos dois temas.
- Iconografia SVG (Lucide) e fontes embutidas (Inter/JetBrains Mono) para paridade entre máquinas.
- Recapturar Home sem first-run, telas de Imagens/Volumes/Redes em claro e 1000 px, diálogos de
  máquina/confirmações e abas de máquina; adicionar harness de regressão visual ao fluxo de validação.

## O que não foi verificado

- Runtime interativo de todas as ações de escrita (mutações), erros de RPC reais, hover/menus de
  contexto, F6/foco em todos os controles, leitor de tela (Orca/AccessKit), IME/ABNT2, zoom/DPI,
  960×600 exato, bandeja SNI/instância única, Podman/QEMU reais.
- Tema claro nas telas além da Home; capturas de diálogos além de "Novo container" e de estados
  de confirmação destrutiva/busca sem resultado.
- Medição de contraste por pixel (os números vêm dos tokens/scripts estáticos, não da imagem).

## Rodadas finais (loop de correção até fechar)

Após o relatório inicial (Nielsen 25/40), o loop percorreu três rodadas de correção + validação:

- **Rodada 1** (`fix/gui-foundations` + `fix/gui-app`, merges `07a980c`/`f665a84`, validação
  `08887f9`): contraste AA dos tokens, foco 2 px, Ghost transparente, tabelas alinhadas, abas
  com scroll, key_value denso, menus/teclado, diálogos/banner/stat/log/portas/auditoria/
  aprovação, teclado/foco (setas≠seleção, F6, Shift+F10, trap de foco, paleta contextual, Enter
  em todas as listas), drawers compacts, ações destrutivas protegidas, Aparência sem duplicação,
  inspetor vazio removido, backend/parsers/short_id/redaction/i18n/pluralização. Revalidação
  visual: `/tmp/uiux-reval.DbCKmz` (37 capturas) — maioria resolvida; 11 bugs novos/parciais.
- **Rodada 2** (`fix/r2-foundations` + `fix/r2-app`, merges `3a0fb35`/`3799455`, validação
  `6644590`): 6 abas cabendo em 360 px, logs com scroll horizontal/fade, cabeçalho de portas,
  cápsula do engine em 2 linhas, paleta com thumb/keep-visible, offline bloqueando nav/escrita +
  first-run com wrap, inspetor limpo ao navegar, toast/eventos localizados sem `appearance.theme`,
  imagem em uso com "Remover mesmo assim…" + confirmação, badge de saída no header, distro/
  recursos formatados, dica do diálogo, copy "barra lateral", ícones SVG básicos, clippy GUI
  zerado. Revalidação: `/tmp/uiux-reval2.r3ptNr` (41 capturas) — todos os itens anteriores
  RESOLVIDOS; restaram 2 parciais (SVG em sidebar/busca/avisos; thumb da paleta/F1) e bugs
  pequenos.
- **Rodada 3** (`fix/r3`, merge `780edd2`, validação `73a89bb`): ícones SVG restantes,
  scroll da paleta/F1 sem vazar ao fundo + thumb custom, plural do diálogo de imagem em uso,
  sidebar offline visualmente desabilitada, banner offline sem duplicação, clippy em alvos de
  teste zerado. Verificação final (`/tmp/uiux-reval3.GIOEOs`, 37 capturas): **todos os itens
  RESOLVIDOS, sem regressões ou bugs novos bloqueantes**.

**Estado final validado:** 83/83 testes non-GUI + 84/84 testes GUI = **167/167**; `cargo fmt`
limpo; `cargo clippy --workspace --exclude podstack-gui --all-targets -- -D warnings` e
`cargo clippy -p podstack-gui --all-targets -- -D warnings` com **0 lints/warnings**; smoke e2e
(daemon/CLI/MCP 69 tools/skill) PASS; validação visual final PASS.

**Ressalvas residuais (não bloqueantes):** `Detalhes técnicos` da aprovação no harness mock
mostra um `argsPreview` divergente gerado pelo próprio mock (não pelo app); offline mantém
`Início` acessível (rota permitida); ainda não exercitados em runtime: contraste medido por
pixel, 960×600 exato, backend Podman/QEMU reais, leitor de tela, IME e operações longas.
As capturas ficam nas pastas temporárias `/tmp/uiux-*` (não versionadas).

---
name: podstack-release
description: Passo a passo para lançar uma versão do PodStack (X.Y.Z) — quais arquivos carregam a versão, como validar localmente e como criar e publicar a tag vX.Y.Z que dispara o release.yml. Use quando pedirem "subir/lançar uma release", "bump de versão", "criar a tag", "publicar a versão" ou "fechar o release".
---

# Release do PodStack

A automação é o [`release.yml`](../../../.github/workflows/release.yml) e o contrato está em
[`docs/engineering/packaging.md`](../../../docs/engineering/packaging.md) §11. Este skill cobre o
que vem **antes** do pipeline: a versão mora em vários arquivos e a tag precisa bater com eles.

## Regras que o pipeline cobra

- Tag = `vX.Y.Z`, anotada, a partir de `main`. O job `publish` **aborta** se `vX.Y.Z` divergir de
  `project(PodStack VERSION X.Y.Z)` no `CMakeLists.txt`.
- As notas da release saem da seção `## [X.Y.Z] - AAAA-MM-DD` do `CHANGELOG.md` (o `awk` para na
  próxima linha `## `). Sem a seção, a release sobe sem notas.
- `main` é protegida: o merge acontece **antes** da tag.

## 1. Escolha a versão

`0.Y.0` para tela/feature nova, `0.Y.Z` para correções. Nunca reescreva uma tag publicada — se algo
saiu errado depois de publicar, corte outra patch.

## 2. Edite a versão

Estes arquivos carregam a versão atual; troque todas as ocorrências pela nova:

| Arquivo | O que muda |
|---|---|
| `CMakeLists.txt:3` | `project(PodStack VERSION X.Y.Z ...)` — **fonte da verdade** |
| `CHANGELOG.md` | renomeie `## [Não lançado]` para `## [X.Y.Z] - AAAA-MM-DD` (o pipeline lê daqui) |
| `packaging/rpm/podstack.spec` | `Version:` **e** uma entrada `%changelog` (`* Wed Nov 18 2026 PodStack contributors <dev@podstack.dev> - X.Y.Z-1` + bullets). Sem o `Version:`, o `rpmbuild` não acha o tarball `podstack-X.Y.Z.tar.gz` |
| `packaging/dev.podstack.PodStack.metainfo.xml` | `<release version="X.Y.Z" date="AAAA-MM-DD"/>` no topo de `<releases>` |
| `docs/user/*.md` | títulos (`# ... — PodStack X.Y.Z`) e menções no texto: `README.md`, `install.md`, `cli.md`, `quickstart.md`, `troubleshooting.md` |
| `web/_data/site.json` | `"version"` — depois rode o gerador (abaixo) |
| `web/*.html` | o gerador acerta título/meta/chrome e o índice; o **corpo** das páginas é texto manual (`grep -c '0\.1\.7' web/*.html`). `web/assets/search-index.js` é gerado, não edite |

```bash
old=0.1.7 new=0.1.8                 # ajuste para a versão atual e a nova
sed -i "s/$old/$new/g" CMakeLists.txt docs/user/*.md
python3 scripts/web_build.py        # chrome, títulos, meta e search-index
git grep -n "$old" -- ':!build' ':!CHANGELOG.md' ':!packaging/rpm/podstack.spec'
```

Dois detalhes que passam batido:

- Os links `README.md#limitações-conhecidas-do-0XY` em `quickstart.md` e `troubleshooting.md` mudam
  com a versão (`0.1.7` → `017`, `0.1.8` → `018`).
- `docs/user/install.md` e `troubleshooting.md` citam nomes de pacote
  (`podstack-X.Y.Z-1.fc44.x86_64.rpm`, `podstack_X.Y.Z_amd64.deb`).

## 3. Valide local

```bash
python3 scripts/web_build.py --check
appstreamcli validate --no-net packaging/dev.podstack.PodStack.metainfo.xml
scripts/check-api-doc.py
cmake --preset dev && cmake --build --preset dev && ctest --preset dev
scripts/build-rpm.sh   # opcional: confere que o spec bate com o CMake (precisa de rpmbuild)
scripts/build-deb.sh   # opcional: nome do .deb sai da versão do CMake
```

## 4. Commit, PR e merge

```bash
git commit -am "release: X.Y.Z — <resumo>"
```

Um PR só do release, com CI verde. Merge em `main`.

## 5. Crie e publique a tag

```bash
git switch main
git pull --ff-only
git tag -a vX.Y.Z -m "PodStack X.Y.Z"
git push origin vX.Y.Z
```

O push da tag dispara o `release.yml` (jobs `rpm`, `deb`, `publish`). Alternativa: Actions →
**Release** → *Run workflow* (`workflow_dispatch`) — aí o pipeline deriva a tag da versão do
`CMakeLists.txt` e o `gh` cria a tag onde o branch padrão apontar. Prefira o push da tag: ela fica
amarrada ao commit que você escolheu.

Erros antes de publicar ainda dão para desfazer:

```bash
git push --delete origin vX.Y.Z
git tag -d vX.Y.Z
```

## 6. Confira o resultado

```bash
gh run watch                     # jobs rpm/deb/publish
gh release view vX.Y.Z           # artefatos e notas
```

Esperado na release: `*.rpm`, `*.deb`, `SHA256SUMS`, `SHA256SUMS.asc`, `*.cdx.json`,
`podstack-update.json` e `podstack-update.json.minisig`. Sem os secrets (`GPG_PRIVATE_KEY`,
`GPG_KEY_ID`, `MINISIGN_PRIVATE_KEY`, `PODSTACK_UPDATE_PUBLIC_KEY`) os pacotes saem sem assinatura e
o updater fica `unconfigured` — assinatura não é bloqueante para publicar, é bloqueante para o
auto-update. Detalhes na tabela de `packaging.md` §11.1.

O site (GitHub Pages) publica a partir de `main` pelo [`pages.yml`](../../../.github/workflows/pages.yml);
confira `web_build.py --check` no PR e o site depois do merge.

## Erros comuns

- Tag sem o `v` (`0.1.8`) → o workflow de release não dispara (só `v*`).
- Tag criada antes do merge, ou em outra branch → a release sai sem o commit.
- `CMakeLists.txt` e `packaging/rpm/podstack.spec` com versões diferentes → RPM falha no `rpmbuild`.
- `CHANGELOG.md` sem `## [X.Y.Z] - data` → release sem notas.
- Esquecer o corpo de `web/*.html` → o site anuncia a versão anterior (aconteceu no 0.1.7).
- Rodar `python3 scripts/web_build.py` só depois de editar o corpo: o índice de busca precisa ser
  regerado por último, senão o `--check` do CI falha.

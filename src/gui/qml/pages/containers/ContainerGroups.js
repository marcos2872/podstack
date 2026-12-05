// SPDX-License-Identifier: GPL-3.0-or-later

// Funções puras do catálogo de Containers: filtro por status/busca/projeto e a
// montagem das linhas agrupadas por projeto. Ficam fora da página porque são a
// parte testável (`tests/qml/tst_container_groups.qml`); textos ficam no QML.

.pragma library

/// Portas do container: o controller manda uma string, mas a página também
/// aceita lista.
function portsText(item) {
    if (!item || !item.ports) {
        return ""
    }
    if (Array.isArray(item.ports)) {
        return item.ports.join(", ")
    }
    return String(item.ports)
}

/// Itens que passam pelos filtros de status, busca e projeto.
/// `project` é "*" (todos), "" (sem projeto) ou o nome do projeto Compose.
function filtered(items, status, searchText, project) {
    const result = []
    const needle = (searchText || "").toLowerCase()
    for (let i = 0; i < items.length; ++i) {
        const item = items[i]
        const running = item.state === "running"
        if (status === "running" && !running) {
            continue
        }
        if (status === "stopped" && running) {
            continue
        }
        if (project !== "*" && (item.project || "") !== project) {
            continue
        }
        if (needle.length > 0) {
            const haystack = ((item.name || "") + " " + (item.image || "") + " " + (item.id || "")
                              + " " + (item.project || "") + " " + (item.service || "") + " "
                              + portsText(item) + " " + (item.status || "")).toLowerCase()
            if (haystack.indexOf(needle) < 0) {
                continue
            }
        }
        result.push(item)
    }
    return result
}

/// Linhas da lista: um cabeçalho por projeto (`kind: "header"`) e os containers
/// embaixo (`kind: "container"`). Projetos em ordem alfabética, sem projeto
/// (string vazia) por último. Grupo recolhido vira só o cabeçalho.
function rows(items, collapsed) {
    const groups = []
    const byProject = {}
    for (let i = 0; i < items.length; ++i) {
        const item = items[i]
        const project = item.project || ""
        if (byProject[project] === undefined) {
            byProject[project] = groups.length
            groups.push({ project: project, items: [] })
        }
        groups[byProject[project]].items.push(item)
    }

    groups.sort(function(a, b) {
        if (a.project === "") {
            return 1
        }
        if (b.project === "") {
            return -1
        }
        const left = a.project.toLowerCase()
        const right = b.project.toLowerCase()
        if (left === right) {
            return 0
        }
        return left < right ? -1 : 1
    })

    const result = []
    for (let g = 0; g < groups.length; ++g) {
        const group = groups[g]
        let running = 0
        for (let i = 0; i < group.items.length; ++i) {
            if (group.items[i].state === "running") {
                ++running
            }
        }
        const isCollapsed = collapsed[group.project] === true
        const ids = []
        for (let i = 0; i < group.items.length; ++i) {
            ids.push(group.items[i].id)
        }
        result.push({
                       kind: "header",
                       project: group.project,
                       running: running,
                       total: group.items.length,
                       collapsed: isCollapsed,
                       // Ids do projeto: as ações do cabeçalho valem para o grupo
                       // inteiro (parar, reiniciar, remover).
                       ids: ids,
                       // O delegate do container lê estes campos em toda linha;
                       // vazios aqui evitam "undefined" no cabeçalho.
                       id: "",
                       name: "",
                       state: "",
                       status: "",
                       health: "",
                       image: "",
                       ports: "",
                       created: "",
                       service: ""
                   })
        if (isCollapsed) {
            continue
        }
        for (let i = 0; i < group.items.length; ++i) {
            // Cópia achatada: o delegate já lê `modelData.name`, `modelData.id`…
            result.push(Object.assign({ kind: "container", project: group.project },
                                      group.items[i]))
        }
    }
    return result
}

/// Projetos do filtro com a contagem de containers. Junta os projetos do
/// Compose (inclusive os que estão parados, sem containers) com os que aparecem
/// nos containers; sem projeto (string vazia) fica por último.
function projects(items, composeProjects) {
    const counts = {}
    for (let i = 0; i < items.length; ++i) {
        const project = items[i].project || ""
        counts[project] = (counts[project] || 0) + 1
    }
    for (let i = 0; i < (composeProjects || []).length; ++i) {
        const project = composeProjects[i]
        if (project && counts[project] === undefined) {
            counts[project] = 0
        }
    }

    const keys = []
    for (const key in counts) {
        if (key !== "") {
            keys.push(key)
        }
    }
    keys.sort(function(a, b) {
        const left = a.toLowerCase()
        const right = b.toLowerCase()
        if (left === right) {
            return 0
        }
        return left < right ? -1 : 1
    })
    if (counts[""] !== undefined) {
        keys.push("")
    }

    const totals = []
    for (let i = 0; i < keys.length; ++i) {
        totals.push(counts[keys[i]])
    }
    return { keys: keys, totals: totals }
}

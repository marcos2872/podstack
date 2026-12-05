// SPDX-License-Identifier: GPL-3.0-or-later
import QtQuick
import QtTest
import "qrc:/qt/qml/PodStack/Pages/containers/ContainerGroups.js" as Groups

// Filtro e agrupamento do catálogo de Containers (ContainerGroups.js).
TestCase {
    name: "ContainerGroups"

    readonly property var items: [
        { id: "a", name: "web", image: "nginx:alpine", project: "stack", state: "running" },
        { id: "b", name: "cache", image: "redis:7-alpine", project: "stack", state: "exited" },
        { id: "c", name: "solo", image: "alpine", project: "", state: "running" },
        { id: "d", name: "qt", image: "fedora:43", project: "qt", state: "running" },
    ]

    function ids(rows) {
        const result = []
        for (let i = 0; i < rows.length; ++i) {
            if (rows[i].kind === "container") {
                result.push(rows[i].id)
            }
        }
        return result
    }

    function test_filterByStatusProjectAndSearch() {
        compare(Groups.filtered(items, "all", "", "*").length, 4)
        compare(Groups.filtered(items, "running", "", "*").length, 3)
        compare(Groups.filtered(items, "stopped", "", "*").length, 1)

        compare(Groups.filtered(items, "all", "", "stack").length, 2)
        compare(Groups.filtered(items, "all", "", "").length, 1)
        compare(Groups.filtered(items, "all", "", "nao-existe").length, 0)

        compare(Groups.filtered(items, "all", "REDIS", "*").length, 1)
        compare(Groups.filtered(items, "all", "stack", "*").length, 2)
        compare(Groups.filtered(items, "running", "redis", "*").length, 0)
    }

    function test_rowsGroupByProject() {
        const rows = Groups.rows(items, ({}))

        // 3 projetos (qt, stack, sem projeto) + 4 containers.
        compare(rows.length, 7)
        compare(rows[0].kind, "header")
        compare(rows[0].project, "qt")
        compare(rows[0].total, 1)
        compare(rows[0].running, 1)
        compare(rows[1].kind, "container")
        compare(rows[1].id, "d")

        // Projetos em ordem alfabética; "sem projeto" por último.
        compare(rows[2].project, "stack")
        compare(rows[2].running, 1)
        compare(rows[2].total, 2)
        compare(rows[2].ids.join(","), "a,b")
        compare(ids(rows), ["d", "a", "b", "c"])
        compare(rows[rows.length - 1].project, "")
        compare(rows[rows.length - 1].id, "c")
    }

    function test_rowsCollapsedGroupShowsOnlyHeader() {
        const rows = Groups.rows(items, ({ stack: true }))

        compare(rows.length, 5)
        compare(rows[2].kind, "header")
        compare(rows[2].project, "stack")
        compare(rows[2].collapsed, true)
        // Recolhido, o grupo continua expondo os ids para as ações do cabeçalho.
        compare(rows[2].ids.join(","), "a,b")
        compare(rows[3].project, "")
        compare(ids(rows), ["d", "c"])
    }

    function test_projectsIncludeComposeProjects() {
        const summary = Groups.projects(items, ["zproject", "stack"])

        // stack aparece nos dois lados e não duplica; "" fica por último.
        compare(summary.keys.join(","), "qt,stack,zproject,")
        compare(summary.totals.join(","), "1,2,0,1")
    }

    function test_portsTextAcceptsListAndString() {
        compare(Groups.portsText({ ports: "8080:80" }), "8080:80")
        compare(Groups.portsText({ ports: ["8080:80", "443:443"] }), "8080:80, 443:443")
        compare(Groups.portsText({}), "")
    }
}

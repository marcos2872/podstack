import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import PodStack.Design
import "ContainerGroups.js" as ContainerGroups

Item {
    id: containersPage

    property var allItems: []
    property var visibleItems: []
    property var selectedIds: ({})
    property int anchorIndex: -1
    property string currentId: ""
    property string pendingOpenId: ""
    property string filterText: ""
    property string filter: "all"
    /// "*" = todos, "" = sem projeto, senão o nome do projeto Compose.
    property string projectFilter: "*"
    /// Projetos recolhidos na lista (vale para esta sessão).
    property var collapsedProjects: ({})
    /// Linhas da lista: cabeçalhos de projeto + containers.
    property var rows: []
    /// Modelo do filtro de projeto; `projectKeys` é paralelo a ele.
    property var projectOptions: [qsTr("Todos os projetos")]
    property var projectKeys: ["*"]
    /// Projeto e ids alvo da remoção confirmada no diálogo.
    property string removeProject: ""
    property var removeProjectIds: []

    signal expandRequested(string id)

    readonly property int containerCount: allItems.length
    readonly property int runningCount: {
        let count = 0
        for (let i = 0; i < allItems.length; ++i) {
            if (allItems[i].state === "running") {
                ++count
            }
        }
        return count
    }
    readonly property int stoppedCount: containerCount - runningCount
    property bool compact: false

    readonly property var filterTabs: [
        { key: "all", label: qsTr("Todos"), count: containerCount },
        { key: "running", label: qsTr("Em execução"), count: runningCount },
        { key: "stopped", label: qsTr("Parados"), count: stoppedCount }
    ]

    onFilterTextChanged: {
        selectionCleared = false
        rebuild()
    }
    onFilterChanged: rebuild()
    onProjectFilterChanged: rebuild()

    function shortId(item) {
        if (!item || !item.id) {
            return ""
        }
        return String(item.id).substring(0, 12)
    }

    // FR-CON-001: idade do container a partir do `created` do engine.
    function ageText(item) {
        if (!item || !item.created) {
            return ""
        }
        const created = Date.parse(item.created)
        if (isNaN(created)) {
            return ""
        }
        const minutes = Math.max(0, Math.floor((Date.now() - created) / 60000))
        if (minutes < 1) {
            return qsTr("agora")
        }
        if (minutes < 60) {
            return qsTr("%1 min").arg(minutes)
        }
        const hours = Math.floor(minutes / 60)
        if (hours < 24) {
            return qsTr("%1 h").arg(hours)
        }
        return qsTr("%1 d").arg(Math.floor(hours / 24))
    }

    function portsText(item) {
        if (!item || !item.ports) {
            return ""
        }
        if (Array.isArray(item.ports)) {
            return item.ports.join(", ")
        }
        return String(item.ports)
    }

    /// Container da linha `row` (null quando a linha é um cabeçalho de projeto).
    function containerAt(row) {
        if (row < 0 || row >= rows.length || rows[row].kind !== "container") {
            return null
        }
        return rows[row]
    }

    function idAt(row) {
        const item = containerAt(row)
        return item === null ? "" : item.id
    }

    function currentItem() {
        for (let i = 0; i < rows.length; ++i) {
            if (rows[i].kind === "container" && rows[i].id === currentId) {
                return rows[i]
            }
        }
        return null
    }

    function rebuild() {
        visibleItems = ContainerGroups.filtered(allItems, filter, filterText, projectFilter)
        rows = ContainerGroups.rows(visibleItems, collapsedProjects)
        syncProjectOptions()

        let index = -1
        for (let i = 0; i < rows.length; ++i) {
            if (rows[i].kind === "container" && rows[i].id === currentId) {
                index = i
                break
            }
        }
        if (index < 0) {
            index = firstContainerRow()
        }
        containerList.currentIndex = index
        currentId = index >= 0 ? rows[index].id : ""
        if (index >= 0 && !selectionCleared && !selectedIds[currentId]) {
            selectOnly(index)
        }
        pruneSelection()
        applyPendingOpen()
    }

    /// Primeira linha de container, preferindo as que estão em execução (o
    /// primeiro projeto pode estar recolhido e ter só o cabeçalho).
    function firstContainerRow() {
        let fallback = -1
        for (let i = 0; i < rows.length; ++i) {
            if (rows[i].kind !== "container") {
                continue
            }
            if (rows[i].state === "running") {
                return i
            }
            if (fallback < 0) {
                fallback = i
            }
        }
        return fallback
    }

    function isCollapsed(project) {
        return collapsedProjects[project] === true
    }

    function setCollapsed(project, collapsed) {
        if (isCollapsed(project) === collapsed) {
            return
        }
        const next = Object.assign({}, collapsedProjects)
        if (collapsed) {
            next[project] = true
        } else {
            delete next[project]
        }
        collapsedProjects = next
        rebuild()
    }

    /// Índice do `projectFilter` no select; 0 (todos) quando o projeto sumiu.
    function projectIndexOf() {
        const index = projectKeys.indexOf(projectFilter)
        return index >= 0 ? index : 0
    }

    /// Opções do filtro: todos + projetos do Compose + os que só existem nos
    /// containers + “sem projeto” (só quando há container avulso).
    function syncProjectOptions() {
        const composeProjects = []
        const composeItems = backend.compose.items || []
        for (let i = 0; i < composeItems.length; ++i) {
            composeProjects.push(composeItems[i].name || "")
        }

        const summary = ContainerGroups.projects(allItems, composeProjects)
        const options = [qsTr("Todos os projetos")]
        const keys = ["*"]
        for (let i = 0; i < summary.keys.length; ++i) {
            const key = summary.keys[i]
            const count = summary.totals[i]
            if (key === "") {
                if (count === 0) {
                    continue
                }
                options.push(qsTr("Sem projeto") + " (" + count + ")")
            } else {
                options.push(count > 0 ? key + " (" + count + ")" : key)
            }
            keys.push(key)
        }

        if (keys.indexOf(projectFilter) < 0) {
            projectFilter = "*"
        }
        projectOptions = options
        projectKeys = keys
        if (projectSelect) {
            projectSelect.currentIndex = projectIndexOf()
        }
    }

    /// Move a seleção para o próximo container, pulando cabeçalhos.
    function moveCurrent(delta) {
        for (let i = containerList.currentIndex + delta; i >= 0 && i < rows.length; i += delta) {
            if (rows[i].kind === "container") {
                selectionCleared = false
                containerList.currentIndex = i
                selectOnly(i)
                return
            }
        }
    }

    /// Recolhe/expande o projeto do container atual (setas esquerda/direita).
    function collapseCurrent(collapsed) {
        const item = containerAt(containerList.currentIndex)
        if (item !== null) {
            setCollapsed(item.project || "", collapsed)
        }
    }

    function openContainer(id) {
        pendingOpenId = id
        applyPendingOpen()
    }

    function applyPendingOpen() {
        if (pendingOpenId.length === 0) {
            return
        }
        for (let i = 0; i < rows.length; ++i) {
            if (rows[i].kind === "container" && rows[i].id === pendingOpenId) {
                currentId = pendingOpenId
                containerList.currentIndex = i
                selectOnly(i)
                pendingOpenId = ""
                return
            }
        }
        // O container pode estar num projeto recolhido: expande e tenta de novo.
        for (let i = 0; i < visibleItems.length; ++i) {
            if (visibleItems[i].id === pendingOpenId) {
                setCollapsed(visibleItems[i].project || "", false)
                return
            }
        }
    }

    function pruneSelection() {
        const next = {}
        let changed = false
        for (const id in selectedIds) {
            let found = false
            for (let i = 0; i < allItems.length; ++i) {
                if (allItems[i].id === id) {
                    found = true
                    break
                }
            }
            if (found) {
                next[id] = true
            } else {
                changed = true
            }
        }
        if (changed) {
            selectedIds = next
        }
    }

    function selectOnly(index) {
        const id = idAt(index)
        if (id === "") {
            return
        }
        const next = {}
        next[id] = true
        selectedIds = next
        anchorIndex = index
        currentId = id
    }

    function toggleSelection(index) {
        const id = idAt(index)
        if (id === "") {
            return
        }
        const next = Object.assign({}, selectedIds)
        if (next[id]) {
            delete next[id]
        } else {
            next[id] = true
        }
        selectedIds = next
        anchorIndex = index
        currentId = id
    }

    function selectRange(index) {
        if (anchorIndex < 0 || idAt(anchorIndex) === "") {
            selectOnly(index)
            return
        }
        const from = Math.min(anchorIndex, index)
        const to = Math.max(anchorIndex, index)
        const next = {}
        for (let row = from; row <= to; ++row) {
            const id = idAt(row)
            if (id !== "") {
                next[id] = true
            }
        }
        selectedIds = next
    }

    /// O usuário limpou a seleção de propósito: o próximo refresh não pode
    /// re-selecionar o container atual (era o "Esc não funciona").
    property bool selectionCleared: false

    function clearSelection() {
        selectedIds = {}
        anchorIndex = -1
        selectionCleared = true
    }

    /// Ação em andamento **neste** container (start/stop/restart/remove…).
    function isBusy(id) {
        return backend.containers.runningTargets[id] !== undefined
    }

    /// Algum container do projeto está com ação em andamento. As linhas de
    /// container não têm `ids`; o QML avalia o cabeçalho delas mesmo invisível.
    function isGroupBusy(ids) {
        if (!ids) {
            return false
        }
        for (let i = 0; i < ids.length; ++i) {
            if (isBusy(ids[i])) {
                return true
            }
        }
        return false
    }

    /// Remoção do projeto inteiro, decidida no cabeçalho do grupo.
    function askRemoveProject(project, ids) {
        removeProject = project
        removeProjectIds = ids
        projectRemoveDialog.open()
    }

    function setContainers(items) {
        allItems = items
        rebuild()
    }

    function openCreate() {
        createImage.text = ""
        createName.text = ""
        createCommand.text = ""
        createPorts.text = ""
        createEnv.text = ""
        createMounts.text = ""
        createLabels.text = ""
        createWorkDir.text = ""
        createUser.text = ""
        createCpus.text = ""
        createMemory.text = ""
        createNetwork.currentIndex = 0
        createRestart.currentIndex = 0
        createRemove.checked = false
        createInit.checked = false
        createPrivileged.checked = false
        createReadOnly.checked = false
        createExposeLan.checked = false
        pendingSpec = ({})
        createError = ""
        createMissingImage = ""
        createDialog.open()
    }

    ColumnLayout {
        anchors.fill: parent
        anchors.leftMargin: containersPage.compact ? 14 : 22
        anchors.rightMargin: containersPage.compact ? 20 : 22
        anchors.topMargin: 20
        anchors.bottomMargin: 20
        spacing: 0

        // Cabeçalho da view
        RowLayout {
            Layout.fillWidth: true
            Layout.bottomMargin: 16
            spacing: 12

            ColumnLayout {
                spacing: 4

                Text {
                    text: qsTr("Containers")
                    color: Theme.textPrimary
                    font.family: Theme.fontFamily
                    font.pixelSize: Theme.fontDisplay
                    font.weight: Font.DemiBold
                    font.letterSpacing: -0.7
                }

                Text {
                    text: containersPage.containerCount
                          + (containersPage.containerCount === 1 ? qsTr(" container")
                                                                 : qsTr(" containers"))
                    color: Theme.textTertiary
                    font.family: Theme.fontFamily
                    font.pixelSize: Theme.fontBody
                }
            }

            Item { Layout.fillWidth: true }

            AppButton {
                text: qsTr("Novo container")
                variant: "primary"
                iconName: "plus"
                onClicked: containersPage.openCreate()
            }

            AppButton {
                text: containersPage.compact ? "" : qsTr("Iniciar todos")
                iconName: "play"
                onClicked: backend.containers.batchAll("start")
                Accessible.name: qsTr("Iniciar todos")
            }

            AppButton {
                text: containersPage.compact ? "" : qsTr("Parar todos")
                iconName: "stop"
                enabled: containersPage.runningCount > 0
                onClicked: stopAllDialog.open()
                Accessible.name: qsTr("Parar todos")
            }

            AppButton {
                variant: "ghost"
                iconName: "refresh"
                onClicked: backend.refresh()
                Accessible.name: qsTr("Atualizar")
            }
        }

        // Filtros
        RowLayout {
            Layout.fillWidth: true
            Layout.bottomMargin: 16
            spacing: 10

            Rectangle {
                implicitWidth: tabsRow.implicitWidth + 6
                implicitHeight: 32
                radius: Theme.radiusSm
                color: Theme.bgSurface2
                border.width: 1
                border.color: Theme.border

                RowLayout {
                    id: tabsRow
                    anchors.fill: parent
                    anchors.margins: 3
                    spacing: 2

                    Repeater {
                        model: containersPage.filterTabs

                        ItemDelegate {
                            id: filterTab
                            readonly property bool active: containersPage.filter === modelData.key

                            implicitHeight: 26
                            implicitWidth: tabLabel.implicitWidth + 20
                            hoverEnabled: true
                            Accessible.name: modelData.label

                            background: Rectangle {
                                radius: Theme.radiusXs
                                color: filterTab.active ? Theme.bgElevated
                                                        : filterTab.hovered ? Theme.bgHover
                                                                            : "transparent"
                            }

                            contentItem: Text {
                                id: tabLabel
                                text: modelData.label + "  " + modelData.count
                                color: filterTab.active ? Theme.textPrimary : Theme.textTertiary
                                font.family: Theme.fontFamily
                                font.pixelSize: Theme.fontMeta
                                font.weight: Font.Medium
                                horizontalAlignment: Text.AlignHCenter
                                verticalAlignment: Text.AlignVCenter
                            }

                            onClicked: containersPage.filter = modelData.key
                        }
                    }
                }
            }

            Item { Layout.fillWidth: true }

            AppSelect {
                id: projectSelect
                Layout.preferredWidth: containersPage.compact ? 150 : 190
                model: containersPage.projectOptions
                currentIndex: containersPage.projectIndexOf()
                Accessible.name: qsTr("Filtrar por projeto")
                onActivated: function(index) {
                    containersPage.projectFilter = containersPage.projectKeys[index]
                }
            }

            Text {
                visible: !containersPage.compact
                text: containersPage.visibleItems.length + qsTr(" de ")
                      + containersPage.containerCount
                color: Theme.textTertiary
                font.family: Theme.fontFamily
                font.pixelSize: Theme.fontMicro
            }
        }

        // Lista + inspector: o divisor é arrastável (antes a largura era fixa).
        SplitView {
            Layout.fillWidth: true
            Layout.fillHeight: true
            spacing: 0

            handle: Item {
                implicitWidth: containersPage.compact ? 12 : 16

                Rectangle {
                    anchors.centerIn: parent
                    width: 1
                    height: parent.height - 24
                    color: SplitHandle.hovered || SplitHandle.pressed ? Theme.borderStrong
                                                                   : Theme.border
                }
            }

            Rectangle {
                id: listPanel
                SplitView.fillWidth: true
                SplitView.fillHeight: true
                SplitView.minimumWidth: containersPage.compact ? 278 : 380
                color: Theme.bgSurface
                radius: Theme.radiusLg
                border.width: 1
                border.color: Theme.border

                ColumnLayout {
                    anchors.fill: parent
                    spacing: 0

                    // A lista começa logo no topo do painel; o espaço
                    // abaixo evita que a primeira linha cubra o canto.
                    Item { Layout.preferredHeight: 6 }

                    ListView {
                        id: containerList
                        objectName: "containerList"
                        Layout.fillWidth: true
                        Layout.fillHeight: true
                        clip: true
                        activeFocusOnTab: true
                        Accessible.role: Accessible.List
                        Accessible.name: qsTr("Containers")
                        model: containersPage.rows
                        ScrollBar.vertical: ScrollBar {}

                        // As setas pulam os cabeçalhos de projeto; esquerda e
                        // direita recolhem/expandem o grupo da linha atual.
                        Keys.onUpPressed: containersPage.moveCurrent(-1)
                        Keys.onDownPressed: containersPage.moveCurrent(1)
                        Keys.onLeftPressed: containersPage.collapseCurrent(true)
                        Keys.onRightPressed: containersPage.collapseCurrent(false)
                        Keys.onReturnPressed: {
                            if (containersPage.currentId.length > 0) {
                                containersPage.openContainer(containersPage.currentId)
                            }
                        }
                        Keys.onEscapePressed: containersPage.clearSelection()

                        delegate: Item {
                            id: containerRow

                            readonly property bool isHeader: modelData.kind === "header"

                            width: ListView.view.width
                            height: isHeader ? 32 : Theme.rowHeight
                            Accessible.name: isHeader
                                            ? (modelData.project.length > 0
                                               ? modelData.project : qsTr("Sem projeto"))
                                              + ", " + modelData.running + " de " + modelData.total
                                            : modelData.name
                            Accessible.role: isHeader ? Accessible.Button : Accessible.ListItem
                            Accessible.selected: !isHeader
                                                 && containersPage.selectedIds[modelData.id] === true

                            readonly property bool hovered: rowHover.hovered

                            HoverHandler { id: rowHover }

                            // Cabeçalho do projeto: clique recolhe/expande o grupo.
                            Item {
                                anchors.fill: parent
                                visible: containerRow.isHeader

                                Rectangle {
                                    anchors.fill: parent
                                    color: containerRow.hovered ? Theme.bgHover : "transparent"

                                    Rectangle {
                                        anchors.top: parent.top
                                        anchors.left: parent.left
                                        anchors.right: parent.right
                                        height: 1
                                        color: Theme.border
                                        visible: index > 0
                                    }
                                }

                                MouseArea {
                                    anchors.fill: parent
                                    cursorShape: Qt.PointingHandCursor
                                    onClicked: containersPage.setCollapsed(modelData.project,
                                                                            !modelData.collapsed)
                                }

                                RowLayout {
                                    anchors.fill: parent
                                    anchors.leftMargin: 10
                                    anchors.rightMargin: 14
                                    spacing: 8

                                    AppIcon {
                                        name: "chevron"
                                        size: 12
                                        rotation: modelData.collapsed ? 0 : 90
                                        color: Theme.textTertiary
                                    }

                                    Text {
                                        Layout.fillWidth: true
                                        text: modelData.project.length > 0
                                              ? modelData.project : qsTr("Sem projeto")
                                        color: Theme.textSecondary
                                        font.family: Theme.fontFamily
                                        font.pixelSize: Theme.fontMeta
                                        font.weight: Font.DemiBold
                                        elide: Text.ElideRight
                                    }

                                    Text {
                                        text: modelData.running + "/" + modelData.total
                                        color: Theme.textTertiary
                                        font.family: Theme.fontFamily
                                        font.pixelSize: Theme.fontMicro
                                    }

                                    // Ação do grupo em andamento (parar/reiniciar o
                                    // projeto inteiro): o spinner também aparece em
                                    // cada linha, via `isBusy(id)`.
                                    AppSpinner {
                                        visible: containersPage.isGroupBusy(modelData.ids)
                                        size: 14
                                        Layout.alignment: Qt.AlignVCenter
                                    }

                                    // Ações do projeto inteiro. Ocupam espaço sempre
                                    // (só aparecem no hover) para o nome não pular.
                                    RowLayout {
                                        spacing: 4
                                        opacity: containerRow.hovered ? 1 : 0

                                        AppButton {
                                            size: "sm"
                                            variant: "ghost"
                                            iconName: modelData.running > 0 ? "stop" : "play"
                                            enabled: !containersPage.isGroupBusy(modelData.ids)
                                            onClicked: backend.containers.batchIds(
                                                           modelData.ids,
                                                           modelData.running > 0 ? "stop"
                                                                                 : "start")
                                            Accessible.name: modelData.running > 0
                                                             ? qsTr("Parar o projeto")
                                                             : qsTr("Iniciar o projeto")
                                        }

                                        AppButton {
                                            size: "sm"
                                            variant: "ghost"
                                            iconName: "rotate"
                                            enabled: !containersPage.isGroupBusy(modelData.ids)
                                            onClicked: backend.containers.batchIds(modelData.ids,
                                                                                   "restart")
                                            Accessible.name: qsTr("Reiniciar o projeto")
                                        }

                                        AppButton {
                                            size: "sm"
                                            variant: "danger"
                                            iconName: "trash"
                                            onClicked: containersPage.askRemoveProject(
                                                           modelData.project, modelData.ids)
                                            Accessible.name: qsTr("Remover o projeto")
                                        }
                                    }
                                }
                            }

                            Item {
                                id: containerContent
                                anchors.fill: parent
                                visible: !containerRow.isHeader

                            Rectangle {
                                anchors.fill: parent
                                color: containersPage.selectedIds[modelData.id]
                                       ? Theme.accentSoft
                                       : containerRow.hovered
                                         ? Qt.rgba(Theme.textPrimary.r, Theme.textPrimary.g,
                                                   Theme.textPrimary.b, 0.03)
                                         : "transparent"

                                Rectangle {
                                    anchors.left: parent.left
                                    anchors.right: parent.right
                                    anchors.bottom: parent.bottom
                                    height: 1
                                    color: Theme.border
                                    visible: index < containersPage.rows.length - 1
                                }
                            }

                            MouseArea {
                                id: rowMouse
                                anchors.fill: parent
                                onClicked: function(mouse) {
                                    containerList.forceActiveFocus()
                                    containersPage.selectionCleared = false
                                    containerList.currentIndex = index
                                    containersPage.currentId = modelData.id
                                    if (mouse.modifiers & Qt.ControlModifier) {
                                        containersPage.toggleSelection(index)
                                    } else if (mouse.modifiers & Qt.ShiftModifier) {
                                        containersPage.selectRange(index)
                                    } else {
                                        containersPage.selectOnly(index)
                                    }
                                }
                            }

                            RowLayout {
                                anchors.fill: parent
                                anchors.leftMargin: 14
                                anchors.rightMargin: 14
                                spacing: 12

                                Rectangle {
                                    Layout.preferredWidth: 8
                                    Layout.preferredHeight: 8
                                    radius: 4
                                    color: modelData.state === "running"
                                           ? (modelData.health === "unhealthy" ? Theme.danger
                                              : modelData.health === "starting" ? Theme.warning
                                                                               : Theme.success)
                                           : Theme.textTertiary
                                }

                                ColumnLayout {
                                    Layout.fillWidth: true
                                    spacing: 2

                                    RowLayout {
                                        Layout.fillWidth: true
                                        spacing: 8

                                        Text {
                                            text: modelData.name
                                            color: Theme.textPrimary
                                            font.family: Theme.fontFamily
                                            font.pixelSize: Theme.fontUi
                                            font.weight: Font.DemiBold
                                            elide: Text.ElideRight
                                            Layout.fillWidth: true
                                        }

                                        AppBadge {
                                            visible: modelData.health === "healthy"
                                            text: qsTr("saudável")
                                            tone: "success"
                                        }

                                        AppBadge {
                                            visible: modelData.health === "unhealthy"
                                            text: qsTr("não saudável")
                                            tone: "danger"
                                        }

                                        AppBadge {
                                            visible: modelData.health === "starting"
                                            text: qsTr("iniciando")
                                            tone: "warning"
                                        }
                                    }

                                    Text {
                                        Layout.fillWidth: true
                                        text: modelData.image
                                              + (containersPage.shortId(modelData).length > 0
                                                 ? "  ·  " + containersPage.shortId(modelData) : "")
                                              + (containersPage.ageText(modelData).length > 0
                                                 ? "  ·  " + containersPage.ageText(modelData) : "")
                                              + (containersPage.portsText(modelData).length > 0
                                                 ? "  ·  " + containersPage.portsText(modelData) : "")
                                        color: Theme.textTertiary
                                        font.family: Theme.fontFamily
                                        font.pixelSize: Theme.fontMeta
                                        elide: Text.ElideRight
                                    }
                                }

                                RowLayout {
                                    spacing: 7

                                    Text {
                                        text: Theme.stateLabel(modelData.state)
                                        ToolTip.visible: containerRow.hovered
                                                         && (modelData.status || "").length > 0
                                        ToolTip.text: modelData.status
                                        ToolTip.delay: 700
                                        color: modelData.state === "running"
                                               ? (modelData.health === "unhealthy" ? Theme.danger
                                                  : modelData.health === "starting" ? Theme.warning
                                                                                    : Theme.success)
                                               : Theme.textTertiary
                                        font.family: Theme.fontFamily
                                        font.pixelSize: Theme.fontMeta
                                    }

                                    AppSpinner {
                                        visible: containersPage.isBusy(modelData.id)
                                        size: 14
                                        Layout.alignment: Qt.AlignVCenter
                                    }

                                    RowLayout {
                                        spacing: 4
                                        // Ações da linha aparecem no hover, na
                                        // seleção e na linha atual: antes só no
                                        // hover, o que as tirava do foco por
                                        // teclado.
                                        visible: containerRow.hovered
                                                 || containersPage.selectedIds[modelData.id]
                                                 || index === containerList.currentIndex

                                        AppButton {
                                            size: "sm"
                                            variant: "ghost"
                                            iconName: modelData.state === "running" ? "stop" : "play"
                                            enabled: !containersPage.isBusy(modelData.id)
                                            onClicked: backend.containers.lifecycle(
                                                           modelData.state === "running" ? "stop" : "start",
                                                           modelData.id)
                                            Accessible.name: modelData.state === "running"
                                                             ? qsTr("Parar") : qsTr("Iniciar")
                                        }

                                        AppButton {
                                            size: "sm"
                                            variant: "ghost"
                                            iconName: "rotate"
                                            enabled: !containersPage.isBusy(modelData.id)
                                            onClicked: backend.containers.lifecycle("restart", modelData.id)
                                            Accessible.name: qsTr("Reiniciar")
                                        }
                                    }
                                }
                            }
                            }
                        }

                        // Estado vazio / carregando / erro / filtro sem resultado
                        AppScreenState {
                            anchors.fill: parent
                            state: !backend.connected ? "error"
                                 : backend.containers.loading ? "loading"
                                 : containersPage.visibleItems.length > 0 ? "ready"
                                 : (containersPage.filterText.length > 0
                                    || containersPage.filter !== "all"
                                    || containersPage.projectFilter !== "*") ? "filteredEmpty"
                                 : "empty"
                            iconName: "containers"
                            emptyTitle: qsTr("Nenhum container encontrado.")
                            emptyHint: qsTr("Crie um pelo botão “Novo container”.")
                            filteredHint: qsTr("Ajuste a busca ou volte para todos.")
                            errorText: backend.error.length > 0
                                       ? backend.error
                                       : qsTr("O podstackd não está acessível.")
                            retrying: backend.containers.loading
                            extraActionText: !backend.connected
                                             ? (backend.serviceActivating
                                                ? qsTr("Reiniciando…")
                                                : qsTr("Reiniciar daemon"))
                                             : ""
                            extraActionBusy: backend.serviceActivating
                            onRetryRequested: backend.refresh()
                            onExtraActionClicked: backend.restartDaemonService()
                            onClearFilterRequested: {
                                containersPage.filterText = ""
                                containersPage.filter = "all"
                                containersPage.projectFilter = "*"
                            }
                        }
                    }
                }
            }

            AppInspector {
                SplitView.preferredWidth: containersPage.compact ? 320 : 480
                SplitView.minimumWidth: containersPage.compact ? 280 : 360
                Layout.fillHeight: true
                selected: containersPage.currentItem()
                onExpandRequested: function(id) {
                    containersPage.expandRequested(id)
                }
            }
        }
    }

    // Criação: mantém o diálogo aberto enquanto o daemon responde, mostra o
    // erro no próprio formulário e oferece o pull quando falta a imagem.
    property var pendingSpec: ({})
    property string createError: ""
    property string createMissingImage: ""
    readonly property bool creating: backend.containers.actionActive

    readonly property var networkOptions: {
        var options = [qsTr("Padrão")]
        var items = backend.networks.items || []
        for (var i = 0; i < items.length; ++i) {
            var name = items[i].name || ""
            if (name.length > 0 && name !== "podman") {
                options.push(name)
            }
        }
        return options
    }

    readonly property var restartOptions: [
        { label: qsTr("Padrão do engine"), value: "" },
        { label: qsTr("Nunca (no)"), value: "no" },
        { label: qsTr("Sempre (always)"), value: "always" },
        { label: qsTr("Se não parado manualmente (unless-stopped)"), value: "unless-stopped" },
        { label: qsTr("Em caso de falha (on-failure)"), value: "on-failure" }
    ]
    readonly property var restartLabels: {
        var labels = []
        for (var i = 0; i < restartOptions.length; ++i) {
            labels.push(restartOptions[i].label)
        }
        return labels
    }

    Connections {
        target: backend.containers
        function onActionFailed(method, code, message) {
            if (method !== "containers.create" || !createDialog.opened) {
                return
            }
            createError = message
            if (code === "PODSTACK_IMAGE_NOT_FOUND") {
                createMissingImage = createImage.text.trim()
            }
        }
        function onContainerCreated(id) {
            if (createDialog.opened) {
                createDialog.close()
            }
        }
    }

    Connections {
        target: backend.images
        function onPullCompleted(ok, reference, error) {
            if (!createDialog.opened || createMissingImage.length === 0
                    || reference !== createMissingImage) {
                return
            }
            if (!ok) {
                createError = error
                return
            }
            createMissingImage = ""
            createError = ""
            backend.containers.createContainer(pendingSpec, true)
        }
    }

    AppModal {
        id: projectRemoveDialog
        title: containersPage.removeProject.length > 0
               ? qsTr("Remover o projeto %1?").arg(containersPage.removeProject)
               : qsTr("Remover os containers sem projeto?")
        modal: true
        width: 440
        anchors.centerIn: parent
        actionController: backend.containers
        background: Rectangle {
            color: Theme.bgSurface
            radius: Theme.radiusLg
            border.width: 1
            border.color: Theme.border
        }
        contentItem: Text {
            Layout.fillWidth: true
            text: (containersPage.removeProjectIds.length === 1
                   ? qsTr("1 container será removido permanentemente.")
                   : qsTr("%1 containers serão removidos permanentemente.")
                         .arg(containersPage.removeProjectIds.length))
                  + " " + qsTr("Volumes nomeados e imagens são mantidos.")
            color: Theme.textPrimary
            font.family: Theme.fontFamily
            font.pixelSize: Theme.fontBody
            wrapMode: Text.WordWrap
        }
        footer: AppFooter {
            Item { Layout.fillWidth: true }
            AppButton {
                text: qsTr("Cancelar")
                variant: "secondary"
                enabled: !projectRemoveDialog.busy
                onClicked: projectRemoveDialog.close()
            }
            AppButton {
                text: qsTr("Remover")
                variant: "danger"
                busy: projectRemoveDialog.busy
                busyText: qsTr("Removendo…")
                enabled: !projectRemoveDialog.busy
                onClicked: projectRemoveDialog.runAction(function() {
                    backend.containers.batchIds(containersPage.removeProjectIds, "remove")
                }, "containers.batch")
            }
        }
    }

    AppModal {
        id: stopAllDialog
        title: qsTr("Parar todos os containers?")
        modal: true
        width: 440
        anchors.centerIn: parent
        actionController: backend.containers
        background: Rectangle {
            color: Theme.bgSurface
            radius: Theme.radiusLg
            border.width: 1
            border.color: Theme.border
        }
        contentItem: Text {
            Layout.fillWidth: true
            text: containersPage.runningCount === 1
                  ? qsTr("1 container será parado.")
                  : qsTr("%1 containers serão parados.").arg(containersPage.runningCount)
            color: Theme.textPrimary
            font.family: Theme.fontFamily
            font.pixelSize: Theme.fontBody
            wrapMode: Text.WordWrap
        }
        footer: AppFooter {
            Item { Layout.fillWidth: true }
            AppButton {
                text: qsTr("Cancelar")
                variant: "secondary"
                enabled: !stopAllDialog.busy
                onClicked: stopAllDialog.close()
            }
            AppButton {
                text: qsTr("Parar")
                variant: "danger"
                busy: stopAllDialog.busy
                busyText: qsTr("Parando…")
                enabled: !stopAllDialog.busy
                onClicked: stopAllDialog.runAction(function() {
                    backend.containers.batchAll("stop")
                }, "containers.batch")
            }
        }
    }

    AppModal {
        id: createDialog
        title: qsTr("Novo container")
        modal: true
        width: 720
        anchors.centerIn: parent
        background: Rectangle {
            color: Theme.bgSurface
            radius: Theme.radiusLg
            border.width: 1
            border.color: Theme.border
        }
        onOpened: {
            createError = ""
            createMissingImage = ""
        }
        contentItem: ColumnLayout {
            spacing: 10

            ScrollView {
                Layout.fillWidth: true
                Layout.preferredHeight: Math.min(createForm.implicitHeight, 430)
                clip: true
                ScrollBar.vertical.policy: ScrollBar.AsNeeded

                ColumnLayout {
                    id: createForm
                    width: parent.width - 16
                    spacing: 8

                    GridLayout {
                        columns: 2
                        Layout.fillWidth: true
                        columnSpacing: 10
                        rowSpacing: 6

                        Text { text: qsTr("Imagem *"); color: Theme.textSecondary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontMeta }
                        AppInput {
                            id: createImage
                            Layout.fillWidth: true
                            placeholderText: "nginx:alpine"
                        }

                        Text { text: qsTr("Nome"); color: Theme.textSecondary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontMeta }
                        AppInput {
                            id: createName
                            Layout.fillWidth: true
                            placeholderText: qsTr("opcional")
                        }

                        Text { text: qsTr("Comando"); color: Theme.textSecondary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontMeta }
                        AppInput {
                            id: createCommand
                            Layout.fillWidth: true
                            placeholderText: qsTr("opcional, sem shell (use sh -c \"...\")")
                        }

                        Text { text: qsTr("Portas"); color: Theme.textSecondary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontMeta }
                        AppInput {
                            id: createPorts
                            Layout.fillWidth: true
                            placeholderText: "8080:80, 127.0.0.1:8081:81"
                        }

                        Text { text: qsTr("Env"); color: Theme.textSecondary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontMeta }
                        AppInput {
                            id: createEnv
                            Layout.fillWidth: true
                            placeholderText: "A=B, C=D"
                        }

                        Text { text: qsTr("Volumes"); color: Theme.textSecondary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontMeta }
                        AppInput {
                            id: createMounts
                            Layout.fillWidth: true
                            placeholderText: "/host:/container, /tmp:/mnt:ro"
                        }

                        Text { text: qsTr("Labels"); color: Theme.textSecondary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontMeta }
                        AppInput {
                            id: createLabels
                            Layout.fillWidth: true
                            placeholderText: "chave=valor, outra=valor"
                        }

                        Text { text: qsTr("Workdir"); color: Theme.textSecondary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontMeta }
                        AppInput {
                            id: createWorkDir
                            Layout.fillWidth: true
                            placeholderText: qsTr("opcional")
                        }

                        Text { text: qsTr("Usuário"); color: Theme.textSecondary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontMeta }
                        AppInput {
                            id: createUser
                            Layout.fillWidth: true
                            placeholderText: qsTr("opcional (uid:gid)")
                        }

                        Text { text: qsTr("Rede"); color: Theme.textSecondary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontMeta }
                        AppSelect {
                            id: createNetwork
                            Layout.fillWidth: true
                            model: containersPage.networkOptions
                            currentIndex: 0
                        }

                        Text { text: qsTr("Reinício"); color: Theme.textSecondary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontMeta }
                        AppSelect {
                            id: createRestart
                            Layout.fillWidth: true
                            model: containersPage.restartLabels
                            currentIndex: 0
                        }

                        Text { text: qsTr("CPUs"); color: Theme.textSecondary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontMeta }
                        AppInput {
                            id: createCpus
                            Layout.fillWidth: true
                            placeholderText: qsTr("opcional (1.5 = 1,5 CPU)")
                            validator: DoubleValidator { bottom: 0; top: 1024; decimals: 3 }
                        }

                        Text { text: qsTr("Memória (MB)"); color: Theme.textSecondary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontMeta }
                        AppInput {
                            id: createMemory
                            Layout.fillWidth: true
                            placeholderText: qsTr("opcional")
                            validator: IntValidator { bottom: 0; top: 1048576 }
                        }
                    }

                    RowLayout {
                        Layout.fillWidth: true
                        AppCheck { id: createRemove; text: qsTr("Remover ao parar") }
                        AppCheck { id: createInit; text: qsTr("Init") }
                        AppCheck { id: createPrivileged; text: qsTr("Privileged") }
                        AppCheck { id: createReadOnly; text: qsTr("Read-only") }
                        Item { Layout.fillWidth: true }
                    }

                    AppCheck {
                        id: createExposeLan
                        text: qsTr("Expor portas na LAN")
                    }

                    Text {
                        Layout.fillWidth: true
                        visible: createExposeLan.checked
                        text: qsTr("Abre as portas publicadas no firewall (firewalld/ufw) e permite acesso de outros dispositivos da rede. Só portas publicadas são afetadas. O acesso é revertido com \u201cFechar LAN\u201d no inspector.")
                        color: Theme.textTertiary
                        font.family: Theme.fontFamily
                        font.pixelSize: Theme.fontMicro
                        wrapMode: Text.WordWrap
                    }
                }
            }

            // Erro do create fica no formulário; o diálogo não fecha e os
            // campos digitados continuam lá.
            Text {
                Layout.fillWidth: true
                visible: createError.length > 0
                text: createError
                color: Theme.danger
                font.family: Theme.fontFamily
                font.pixelSize: Theme.fontMicro
                wrapMode: Text.WordWrap
            }

            RowLayout {
                Layout.fillWidth: true
                visible: createMissingImage.length > 0
                spacing: 8

                AppButton {
                    text: backend.images.pullActive ? qsTr("Baixando…") : qsTr("Baixar imagem")
                    variant: "secondary"
                    size: "sm"
                    enabled: !backend.images.pullActive
                    onClicked: backend.images.pullImage(createMissingImage)
                }
                AppSpinner {
                    visible: backend.images.pullActive
                }
                Text {
                    Layout.fillWidth: true
                    text: backend.images.pullStatus
                    color: Theme.textTertiary
                    font.family: Theme.fontFamily
                    font.pixelSize: Theme.fontMicro
                    elide: Text.ElideRight
                }
            }
        }
        footer: AppFooter {
            Item { Layout.fillWidth: true }
            AppButton {
                text: qsTr("Cancelar")
                variant: "secondary"
                onClicked: {
                    if (backend.images.pullActive) {
                        backend.images.cancelPull()
                    }
                    createDialog.close()
                }
            }
            AppButton {
                text: containersPage.creating ? qsTr("Criando…") : qsTr("Criar e iniciar")
                variant: "primary"
                enabled: createImage.text.trim().length > 0 && !containersPage.creating
                onClicked: {
                    createError = ""
                    createMissingImage = ""
                    var restartIndex = createRestart.currentIndex
                    var networkIndex = createNetwork.currentIndex
                    containersPage.pendingSpec = {
                        image: createImage.text,
                        name: createName.text,
                        command: createCommand.text,
                        portsText: createPorts.text,
                        envText: createEnv.text,
                        mountsText: createMounts.text,
                        labelsText: createLabels.text,
                        workDir: createWorkDir.text,
                        user: createUser.text,
                        network: networkIndex > 0 ? containersPage.networkOptions[networkIndex] : "",
                        restartPolicy: restartIndex >= 0 && restartIndex < containersPage.restartOptions.length
                                        ? containersPage.restartOptions[restartIndex].value : "",
                        cpus: parseFloat(createCpus.text) || 0,
                        memoryMb: parseInt(createMemory.text, 10) || 0,
                        remove: createRemove.checked,
                        init: createInit.checked,
                        privileged: createPrivileged.checked,
                        readOnly: createReadOnly.checked,
                        exposeLan: createExposeLan.checked
                    }
                    backend.containers.createContainer(containersPage.pendingSpec, true)
                }
            }
        }
    }
}

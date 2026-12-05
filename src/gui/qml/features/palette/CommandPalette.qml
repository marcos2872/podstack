// SPDX-License-Identifier: GPL-3.0-or-later
import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import PodStack.Design

// Paleta de comandos (Ctrl+K).
//
// O app tinha 11 atalhos e nenhum lugar que os mostrasse: existiam para quem já
// sabia. A paleta dá nome, atalho e destino a tudo que a janela sabe fazer.
Item {
    id: root

    /// Lista de { key, label, shortcut? }.
    property var commands: []
    /// Espelho da busca (o foco vive no campo interno).
    property alias queryText: queryField.text
    signal runRequested(string key)

    visible: false
    anchors.fill: parent
    z: 300

    readonly property var matches: {
        const needle = queryField.text.toLowerCase()
        if (needle.length === 0) {
            return root.commands
        }
        return root.commands.filter(function(entry) {
            return (entry.label + " " + (entry.shortcut || "")).toLowerCase()
                   .indexOf(needle) >= 0
        })
    }

    property int currentIndex: 0

    function open() {
        queryField.text = ""
        root.currentIndex = 0
        root.visible = true
        queryField.forceActiveFocus()
    }

    function close() {
        root.visible = false
    }

    function runAt(index) {
        if (index < 0 || index >= root.matches.length) {
            return
        }
        const key = root.matches[index].key
        root.close()
        root.runRequested(key)
    }

    onVisibleChanged: {
        if (!visible) {
            queryField.text = ""
        }
    }

    Rectangle {
        anchors.fill: parent
        color: Theme.overlay

        MouseArea {
            anchors.fill: parent
            onClicked: root.close()
        }
    }

    Rectangle {
        id: panel

        width: Math.min(620, root.width - 96)
        height: Math.min(content.implicitHeight, root.height - 160)
        anchors.horizontalCenter: parent.horizontalCenter
        y: Math.max(72, (root.height - height) / 3)
        radius: Theme.radiusLg
        color: Theme.bgSurface
        border.width: 1
        border.color: Theme.borderStrong

        ColumnLayout {
            id: content

            anchors.fill: parent
            anchors.margins: 12
            spacing: 10

            RowLayout {
                Layout.fillWidth: true
                spacing: 8

                AppIcon {
                    name: "search"
                    size: 15
                    color: Theme.textTertiary
                }

                AppInput {
                    id: queryField
                    Layout.fillWidth: true
                    implicitHeight: 34
                    placeholderText: qsTr("Ir para, abrir, executar…")
                    Accessible.name: qsTr("Comando")

                    onTextChanged: root.currentIndex = 0

                    Keys.onDownPressed: {
                        root.currentIndex = Math.min(root.currentIndex + 1,
                                                     root.matches.length - 1)
                        commandList.positionViewAtIndex(root.currentIndex, ListView.Contain)
                    }
                    Keys.onUpPressed: {
                        root.currentIndex = Math.max(root.currentIndex - 1, 0)
                        commandList.positionViewAtIndex(root.currentIndex, ListView.Contain)
                    }
                    Keys.onReturnPressed: root.runAt(root.currentIndex)
                    Keys.onEnterPressed: root.runAt(root.currentIndex)
                    Keys.onEscapePressed: root.close()
                }

                Text {
                    text: "Esc"
                    color: Theme.textTertiary
                    font.family: Theme.monoFamily
                    font.pixelSize: Theme.fontMicro
                }
            }

            Rectangle {
                Layout.fillWidth: true
                Layout.preferredHeight: 1
                color: Theme.border
            }

            ListView {
                id: commandList

                Layout.fillWidth: true
                Layout.fillHeight: true
                Layout.preferredHeight: Math.min(contentHeight,
                                                 root.matches.length * 32 + 4)
                clip: true
                model: root.matches
                currentIndex: root.currentIndex
                ScrollBar.vertical: ScrollBar {}

                delegate: ItemDelegate {
                    id: entry

                    required property int index
                    required property var modelData

                    width: commandList.width
                    implicitHeight: 32
                    hoverEnabled: true
                    focusPolicy: Qt.NoFocus
                    highlighted: entry.index === root.currentIndex

                    Accessible.name: entry.modelData.label
                    onClicked: root.runAt(entry.index)

                    background: Rectangle {
                        radius: Theme.radiusXs
                        color: entry.highlighted ? Theme.accentSoft
                                                 : entry.hovered ? Theme.bgHover
                                                                 : "transparent"
                        FocusRing { focused: entry.highlighted }
                    }

                    contentItem: RowLayout {
                        spacing: 10

                        Text {
                            Layout.fillWidth: true
                            text: entry.modelData.label
                            color: entry.highlighted ? Theme.textPrimary : Theme.textSecondary
                            font.family: Theme.fontFamily
                            font.pixelSize: Theme.fontBody
                            elide: Text.ElideRight
                            verticalAlignment: Text.AlignVCenter
                        }

                        Text {
                            visible: (entry.modelData.shortcut || "").length > 0
                            text: entry.modelData.shortcut || ""
                            color: Theme.textTertiary
                            font.family: Theme.monoFamily
                            font.pixelSize: Theme.fontMicro
                            verticalAlignment: Text.AlignVCenter
                        }
                    }
                }
            }

            Text {
                Layout.fillWidth: true
                visible: root.matches.length === 0
                text: qsTr("Nenhum comando corresponde.")
                color: Theme.textTertiary
                font.family: Theme.fontFamily
                font.pixelSize: Theme.fontMeta
                horizontalAlignment: Text.AlignHCenter
                topPadding: 12
                bottomPadding: 12
            }

            Text {
                Layout.fillWidth: true
                text: qsTr("↑ ↓ navegar · Enter executar · Esc fechar")
                color: Theme.textTertiary
                font.family: Theme.fontFamily
                font.pixelSize: Theme.fontMicro
            }
        }
    }
}

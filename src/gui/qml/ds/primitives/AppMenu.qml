// SPDX-License-Identifier: GPL-3.0-or-later
import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import PodStack.Design

// Menu de ações do PodStack.
//
// Não usa o `Menu` do QtQuick.Controls de propósito: ele herda o estilo do
// sistema e abriria claro no meio de uma UI escura. Aqui o popup é desenhado
// com os tokens do tema.
//
// `actions` é uma lista de { key, text, icon?, shortcut?, enabled?, danger?,
// checked?, separator? }.
Popup {
    id: root

    property var actions: []
    signal triggered(string key)

    readonly property int itemHeight: 30

    width: 244
    implicitHeight: column.implicitHeight + 10
    padding: 5
    modal: false
    focus: true
    closePolicy: Popup.CloseOnEscape | Popup.CloseOnPressOutside

    background: Rectangle {
        color: Theme.bgElevated
        radius: Theme.radiusSm
        border.width: 1
        border.color: Theme.borderStrong
    }

    contentItem: Column {
        id: column

        spacing: 1

        Repeater {
            model: root.actions

            Item {
                id: slot

                readonly property var entry: modelData

                width: column.width
                height: slot.entry.separator === true ? 9 : root.itemHeight

                Rectangle {
                    visible: slot.entry.separator === true
                    anchors.verticalCenter: parent.verticalCenter
                    x: 6
                    width: parent.width - 12
                    height: 1
                    color: Theme.border
                }

                ItemDelegate {
                    id: item

                    anchors.fill: parent
                    visible: slot.entry.separator !== true
                    enabled: slot.entry.enabled !== false
                    hoverEnabled: true
                    opacity: enabled ? 1.0 : 0.45

                    // Fechar o menu não pode roubar o foco do controle anterior.
                    focusPolicy: Qt.NoFocus

                    Accessible.name: slot.entry.text || ""

                    onClicked: {
                        root.triggered(slot.entry.key)
                        root.close()
                    }

                    background: Rectangle {
                        radius: Theme.radiusXs
                        color: item.hovered ? Theme.bgHover : "transparent"
                    }

                    contentItem: RowLayout {
                        spacing: 8

                        AppIcon {
                            visible: (slot.entry.icon || "").length > 0
                            name: slot.entry.icon || ""
                            size: 14
                            color: slot.entry.danger === true ? Theme.danger : Theme.textSecondary
                            Layout.alignment: Qt.AlignVCenter
                        }

                        Text {
                            Layout.fillWidth: true
                            text: slot.entry.text || ""
                            color: slot.entry.danger === true ? Theme.danger : Theme.textPrimary
                            font.family: Theme.fontFamily
                            font.pixelSize: Theme.fontBody
                            elide: Text.ElideRight
                            verticalAlignment: Text.AlignVCenter
                        }

                        Text {
                            visible: (slot.entry.shortcut || "").length > 0
                            text: slot.entry.shortcut || ""
                            color: Theme.textTertiary
                            font.family: Theme.monoFamily
                            font.pixelSize: Theme.fontMicro
                            verticalAlignment: Text.AlignVCenter
                        }

                        AppIcon {
                            visible: slot.entry.checked === true
                            name: "check"
                            size: 13
                            color: Theme.indigo400
                            Layout.alignment: Qt.AlignVCenter
                        }
                    }
                }
            }
        }
    }
}

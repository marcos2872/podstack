// SPDX-License-Identifier: GPL-3.0-or-later
import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import PodStack.Design

// Aba "Stats" do detalhe do container: um gráfico por métrica (CPU, RAM, rede,
// disco), empilhados em uma coluna.
ScrollView {
    id: root

    readonly property var stats: backend.containerDetail.stats || ({})
    readonly property bool hasStats: Object.keys(stats).length > 0

    clip: true
    contentWidth: availableWidth
    ScrollBar.vertical: ScrollBar {}

    ColumnLayout {
        x: 20
        y: 12
        width: Math.max(0, root.availableWidth - 40)
        spacing: 12

        RowLayout {
            Layout.fillWidth: true
            spacing: 8

            Text {
                Layout.fillWidth: true
                text: qsTr("Uso do container")
                color: Theme.textPrimary
                font.family: Theme.fontFamily
                font.pixelSize: Theme.fontTitle
                font.weight: Font.DemiBold
            }

            Text {
                text: qsTr("amostra ~1 s · 60 pontos")
                color: Theme.textTertiary
                font.family: Theme.fontFamily
                font.pixelSize: Theme.fontMicro
            }
        }

        ContainerMetricsGrid {
            columnCount: 1
        }

        Text {
            Layout.fillWidth: true
            visible: backend.containerDetail.statsError.length > 0
            text: backend.containerDetail.statsError
            color: Theme.danger
            font.family: Theme.fontFamily
            font.pixelSize: Theme.fontMicro
            wrapMode: Text.WordWrap
        }

        Text {
            Layout.fillWidth: true
            visible: !root.hasStats && backend.containerDetail.statsError.length === 0
            text: qsTr("Aguardando amostras do container…")
            color: Theme.textTertiary
            font.family: Theme.fontFamily
            font.pixelSize: Theme.fontMicro
            wrapMode: Text.WordWrap
        }

        Item { Layout.preferredHeight: 12 }
    }
}

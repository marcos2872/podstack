import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import PodStack.Design

// Aba "Visão geral" do detalhe do container: métricas ao vivo.
ScrollView {
    id: root

    property string stateText: ""
    property string statusText: ""
    property int metricColumns: 2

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
                text: qsTr("Métricas ao vivo")
                color: Theme.textPrimary
                font.family: Theme.fontFamily
                font.pixelSize: Theme.fontTitle
                font.weight: Font.DemiBold
            }

            Text {
                text: backend.containerDetail.loading ? qsTr("carregando inspect…")
                                                             : qsTr("stats ~1 s")
                color: Theme.textTertiary
                font.family: Theme.fontFamily
                font.pixelSize: Theme.fontMicro
            }
        }

        ContainerMetricsGrid {
            columnCount: root.metricColumns
        }

        RowLayout {
            Layout.fillWidth: true
            spacing: 8

            Text {
                Layout.fillWidth: true
                text: qsTr("PIDs: %1 · estado: %2 · %3")
                          .arg(String(backend.containerDetail.stats.pids || "—"))
                          .arg(root.stateText.length > 0 ? root.stateText : "—")
                          .arg(root.statusText)
                color: Theme.textTertiary
                font.family: Theme.fontFamily
                font.pixelSize: Theme.fontMicro
                elide: Text.ElideRight
            }

            Text {
                visible: backend.containerDetail.statsError.length > 0
                text: backend.containerDetail.statsError
                color: Theme.danger
                font.family: Theme.fontFamily
                font.pixelSize: Theme.fontMicro
                elide: Text.ElideRight
            }
        }

        Item { Layout.preferredHeight: 12 }
    }
}

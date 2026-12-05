// SPDX-License-Identifier: GPL-3.0-or-later
import QtQuick
import QtQuick.Layouts
import PodStack.Design

// Cards de CPU/RAM/rede/disco do detalhe do container. A Visão geral usa duas
// colunas; a aba Stats usa uma (gráficos empilhados).
GridLayout {
    id: grid

    property int columnCount: 2

    Layout.fillWidth: true
    columnSpacing: 12
    rowSpacing: 12
    columns: grid.columnCount

    readonly property var stats: backend.containerDetail.stats || ({})

    function formatBytes(value) {
        const number = Number(value || 0)
        if (number <= 0) {
            return "0 B"
        }
        const units = ["B", "kB", "MB", "GB", "TB"]
        let scaled = number
        let index = 0
        while (scaled >= 1000 && index < units.length - 1) {
            scaled /= 1000
            ++index
        }
        return scaled.toFixed(index === 0 ? 0 : 1) + " " + units[index]
    }

    DetailMetricCard {
        label: qsTr("CPU")
        value: backend.containerDetail.stats.cpu_percent || "—"
        detailText: qsTr("histórico de 60 amostras")
        values: backend.containerDetail.cpuHistory
        accent: Theme.cyan
        maxValue: 100
    }

    DetailMetricCard {
        label: qsTr("RAM")
        value: {
            if (Number(grid.stats.memLimitBytes || 0) > 0) {
                return grid.formatBytes(grid.stats.memUsedBytes) + " / "
                       + grid.formatBytes(grid.stats.memLimitBytes)
            }
            return grid.stats.mem_usage || "—"
        }
        detailText: backend.containerDetail.stats.mem_percent || qsTr("aguardando amostras")
        values: backend.containerDetail.memHistory
        accent: Theme.indigo400
        maxValue: 100
    }

    DetailMetricCard {
        label: qsTr("REDE  ↓ / ↑")
        value: {
            if (grid.stats.netRxBytes !== undefined) {
                return "↓ " + grid.formatBytes(grid.stats.netRxBytes) + "   ↑ "
                       + grid.formatBytes(grid.stats.netTxBytes)
            }
            return grid.stats.net_io || "—"
        }
        detailText: qsTr("RX (ciano) e TX (índigo), acumulados")
        values: backend.containerDetail.netRxHistory
        secondaryValues: backend.containerDetail.netTxHistory
        accent: Theme.cyan
        autoScale: true
    }

    DetailMetricCard {
        label: qsTr("DISCO  R / W")
        value: {
            if (grid.stats.diskReadBytes !== undefined) {
                return "R " + grid.formatBytes(grid.stats.diskReadBytes) + "   W "
                       + grid.formatBytes(grid.stats.diskWriteBytes)
            }
            return grid.stats.block_io || "—"
        }
        detailText: qsTr("leitura (ciano) e escrita (índigo), acumuladas")
        values: backend.containerDetail.diskReadHistory
        secondaryValues: backend.containerDetail.diskWriteHistory
        accent: Theme.cyan
        autoScale: true
    }
}

pragma Singleton
import QtQuick

// Design tokens do PodStack.
// Singleton: `Theme.dark` alterna o tema em toda a UI de forma reativa.
QtObject {
    id: root

    property bool dark: true
    // Multiplicador global de tipografia; aplicado em runtime por Main.qml.
    property real fontScale: 1.0

    // Superfícies
    readonly property color bgBase: dark ? "#080a0f" : "#f5f6fa"
    readonly property color bgSidebar: dark ? "#0a0c11" : "#ffffff"
    readonly property color bgSurface: dark ? "#0e1118" : "#ffffff"
    readonly property color bgSurface2: dark ? "#12161f" : "#f7f8fc"
    readonly property color bgElevated: dark ? "#171c27" : "#eef0f7"
    readonly property color bgHover: dark ? "#1c2230" : "#e7eaf3"
    readonly property color border: dark ? "#1d2330" : "#e4e7ef"
    readonly property color borderStrong: dark ? "#2a3242" : "#d3d8e4"

    // Texto
    readonly property color textPrimary: dark ? "#e7eaf0" : "#171a22"
    readonly property color textSecondary: dark ? "#9aa3b5" : "#5b6475"
    readonly property color textTertiary: dark ? "#7a8396" : "#667085"
    readonly property color textDisabled: dark ? "#4d5668" : "#aab1c0"

    // Marca e acentos
    readonly property color indigo700: "#3730a3"
    // #5b5ee8 nos dois temas: com #6366f1 o texto branco do botão primário
    // ficava em 4.47:1, abaixo de AA para 12 px.
    readonly property color indigo500: "#5b5ee8"
    readonly property color indigo400: dark ? "#818cf8" : "#4f46e5"
    readonly property color accentSoft: dark ? Qt.rgba(99 / 255, 102 / 255, 241 / 255, 0.12)
                                            : Qt.rgba(91 / 255, 94 / 255, 232 / 255, 0.10)
    readonly property color cyan: dark ? "#22d3ee" : "#0891b2"

    // Estados
    readonly property color success: dark ? "#34d399" : "#059669"
    readonly property color successSoft: dark ? Qt.rgba(52 / 255, 211 / 255, 153 / 255, 0.12)
                                              : Qt.rgba(5 / 255, 150 / 255, 105 / 255, 0.10)
    readonly property color warning: dark ? "#fbbf24" : "#b45309"
    readonly property color warningSoft: dark ? Qt.rgba(251 / 255, 191 / 255, 36 / 255, 0.12)
                                              : Qt.rgba(180 / 255, 83 / 255, 9 / 255, 0.10)
    readonly property color danger: dark ? "#f87171" : "#dc2626"
    readonly property color dangerSoft: dark ? Qt.rgba(248 / 255, 113 / 255, 113 / 255, 0.12)
                                             : Qt.rgba(220 / 255, 38 / 255, 38 / 255, 0.10)
    readonly property color info: dark ? "#58a6ff" : "#0969da"

    // Utilitários
    readonly property color terminalBg: dark ? "#0a0d13" : "#141821"
    readonly property color scroll: dark ? "#2a3344" : "#cfd5e1"
    readonly property color shadow: dark ? Qt.rgba(0, 0, 0, 0.38) : Qt.rgba(16 / 255, 24 / 255, 40 / 255, 0.16)
    readonly property color overlay: Qt.rgba(0, 0, 0, dark ? 0.42 : 0.24)

    // Tipografia
    readonly property string fontFamily: "Inter"
    readonly property string monoFamily: "JetBrains Mono"
    readonly property real fontMicro: 11 * root.fontScale
    readonly property real fontMeta: 11.5 * root.fontScale
    readonly property real fontBody: 12.5 * root.fontScale
    readonly property real fontUi: 13 * root.fontScale
    readonly property real fontTitle: 15 * root.fontScale
    readonly property real fontHeading: 19 * root.fontScale
    readonly property real fontDisplay: 23 * root.fontScale

    // Raios
    readonly property int radiusXs: 6
    readonly property int radiusSm: 8
    readonly property int radius: 10
    readonly property int radiusLg: 14

    // Espaçamento
    readonly property int spacingXs: 4
    readonly property int spacingSm: 6
    readonly property int spacing: 8
    readonly property int spacingMd: 12
    readonly property int spacingLg: 14
    readonly property int spacingXl: 20

    // Métricas
    readonly property int sidebarWidth: 236
    readonly property int topbarHeight: 58
    readonly property int statusbarHeight: 30
    readonly property int navItemHeight: 34
    readonly property int rowHeight: 56
    readonly property int controlHeight: 32
    readonly property int controlHeightSm: 27
    readonly property int duration: 160

    // Timestamp do engine vem em ISO com nanossegundos. A UI mostra data local
    // curta e mantém o valor cru quando não dá para interpretar.
    function formatTimestamp(value) {
        if (!value) {
            return "—"
        }
        const date = new Date(value)
        return isNaN(date.getTime()) ? String(value)
                                     : Qt.formatDateTime(date, "dd/MM/yyyy HH:mm")
    }

    // Estados vêm do engine em inglês; a UI mostra o rótulo traduzido e deixa
    // o valor cru para o Inspect/tooltip.
    function stateLabel(state) {
        // O engine varia a caixa ("Running" em pods, "running" em containers).
        switch (String(state).toLowerCase()) {
        case "running": return qsTr("em execução")
        case "created": return qsTr("criado")
        case "exited": return qsTr("finalizado")
        case "paused": return qsTr("pausado")
        case "restarting": return qsTr("reiniciando")
        case "removing": return qsTr("removendo")
        case "dead": return qsTr("morto")
        case "degraded": return qsTr("degradado")
        case "success": return qsTr("concluído")
        case "failed": return qsTr("falhou")
        case "cancelled": return qsTr("cancelado")
        case "queued": return qsTr("na fila")
        case "starting": return qsTr("iniciando")
        case "stopping": return qsTr("parando")
        default: return state ? String(state) : qsTr("desconhecido")
        }
    }

    // Machines são substantivo feminino ("a machine está parada").
    function machineStateLabel(state) {
        switch (state) {
        case "running": return qsTr("em execução")
        case "starting": return qsTr("iniciando")
        case "stopping": return qsTr("parando")
        case "stopped": return qsTr("parada")
        case "provisioning": return qsTr("provisionando")
        case "deleting": return qsTr("removendo")
        case "deleted": return qsTr("removida")
        case "error": return qsTr("erro")
        default: return state ? String(state) : qsTr("desconhecida")
        }
    }
}

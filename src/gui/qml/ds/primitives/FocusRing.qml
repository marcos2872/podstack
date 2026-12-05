// SPDX-License-Identifier: GPL-3.0-or-later
import QtQuick
import PodStack.Design

// Anel de foco padrão. Repete o tratamento de AppInput nos controles que não
// têm borda própria para mostrar o foco por teclado.
Rectangle {
    id: root

    /// O controle precisa do foco (`control.activeFocus`).
    property bool focused: false
    property int radiusBase: Theme.radiusSm

    anchors.fill: parent
    anchors.margins: -3
    radius: root.radiusBase + 3
    color: "transparent"
    border.width: 1
    border.color: Theme.indigo400
    visible: root.focused
    z: -1
}

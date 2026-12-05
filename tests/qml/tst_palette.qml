// SPDX-License-Identifier: GPL-3.0-or-later
import QtQuick
import QtTest
import PodStack.Features

// Contrato da paleta de comandos: filtro por rótulo/atalho, índice reiniciado
// a cada busca e execução emitindo a chave do comando escolhido.
TestCase {
    name: "CommandPalette"

    SignalSpy {
        id: spy
        signalName: "runRequested"
    }

    Component {
        id: paletteComponent

        CommandPalette {
            commands: [
                { key: "settings", label: "Abrir configurações", shortcut: "Ctrl+," },
                { key: "refresh", label: "Atualizar a seção atual", shortcut: "F5" },
                { key: "go:images", label: "Ir para Imagens" }
            ]
        }
    }

    function init() {
        spy.clear()
    }

    function test_matchesAllWhenEmpty() {
        const palette = createTemporaryObject(paletteComponent, null)
        verify(palette !== null)
        palette.open()
        compare(palette.matches.length, 3)
    }

    function test_filtersByLabelAndShortcut() {
        const palette = createTemporaryObject(paletteComponent, null)
        palette.open()

        palette.queryText = "atualizar"
        compare(palette.matches.length, 1)
        compare(palette.matches[0].key, "refresh")

        palette.queryText = "ctrl"
        compare(palette.matches.length, 1)
        compare(palette.matches[0].key, "settings")

        palette.queryText = "nada-combina"
        compare(palette.matches.length, 0)
    }

    function test_runEmitsKeyAndCloses() {
        const palette = createTemporaryObject(paletteComponent, null)
        spy.target = palette
        palette.open()
        palette.runAt(0)
        compare(spy.count, 1)
        compare(spy.signalArguments[0][0], "settings")
        compare(palette.visible, false)
    }

    function test_runAtOutOfRangeIsNoop() {
        const palette = createTemporaryObject(paletteComponent, null)
        spy.target = palette
        palette.open()
        palette.runAt(7)
        compare(spy.count, 0)
    }
}

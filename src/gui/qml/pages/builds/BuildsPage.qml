import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import PodStack.Design

ColumnLayout {
    id: buildsView

    spacing: 0

    property bool compact: false

    SelectionState { id: buildSelection }

    readonly property bool hasPlatforms: {
        for (let i = 0; i < backend.builds.items.length; ++i) {
            const build = backend.builds.items[i]
            if (build && build.platforms && build.platforms.length > 0)
                return true
        }
        return false
    }

    AppViewHeader {
        Layout.fillWidth: true
        Layout.leftMargin: compact ? 14 : 22
        Layout.rightMargin: compact ? 20 : 22
        Layout.topMargin: 20
        Layout.bottomMargin: 16
        title: qsTr("Builds")
        subtitle: backend.builds.items.length + qsTr(" registros")

        Text {
            visible: backend.builds.buildStatus.length > 0
            text: backend.builds.buildStatus
            color: backend.builds.buildActive ? Theme.cyan : Theme.textTertiary
            font.family: Theme.fontFamily
            font.pixelSize: Theme.fontMicro
            elide: Text.ElideRight
            Layout.maximumWidth: 260
        }

        AppButton {
            text: qsTr("Novo build")
            variant: "primary"
            iconName: "plus"
            onClicked: {
                buildContext.text = ""
                buildDockerfile.text = "Dockerfile"
                buildTag.text = ""
                buildArgs.text = ""
                buildPlatform.text = ""
                buildDialog.open()
            }
        }

        Text {
            visible: buildSelection.count > 0
            text: buildSelection.count + qsTr(" selecionados")
            color: Theme.indigo400
            font.family: Theme.fontFamily
            font.pixelSize: Theme.fontMeta
        }

        AppButton {
            visible: buildSelection.count > 0 && !backend.builds.buildActive
            text: qsTr("Remover")
            variant: "danger"
            iconName: "trash"
            onClicked: backend.builds.batchBuilds(buildSelection.ids())
            Accessible.name: qsTr("Remover builds selecionados")
        }

        AppButton {
            visible: buildSelection.count === 0 || backend.builds.buildActive
            text: backend.builds.buildActive ? qsTr("Cancelar") : qsTr("Remover")
            variant: backend.builds.buildActive ? "secondary" : "danger"
            enabled: backend.builds.buildActive || buildsList.currentRow >= 0
            onClicked: {
                if (backend.builds.buildActive) {
                    backend.builds.cancelBuild()
                } else if (buildsList.currentRow >= 0) {
                    backend.builds.removeBuild(backend.builds.items[buildsList.currentRow].id)
                }
            }
        }

        AppButton {
            variant: "ghost"
            iconName: "refresh"
            onClicked: backend.builds.refresh()
            Accessible.name: qsTr("Atualizar")
        }
    }

    AppErrorBanner {
        Layout.fillWidth: true
        Layout.leftMargin: 22
        Layout.rightMargin: 22
        Layout.bottomMargin: 8
        message: backend.builds.lastError
        actionText: qsTr("Dispensar")
        onActionClicked: backend.builds.dismissError()
    }

    RowLayout {
        Layout.fillWidth: true
        Layout.fillHeight: true
        Layout.leftMargin: compact ? 14 : 22
        Layout.rightMargin: compact ? 20 : 22
        Layout.bottomMargin: 20
        spacing: compact ? 12 : 16

        AppCatalogList {
            id: buildsList
            Layout.preferredWidth: compact ? 280 : (buildsView.hasPlatforms ? 560 : 460)
            Layout.minimumWidth: 280
            Layout.fillHeight: true
            emptyIcon: "builds"
            emptyText: qsTr("Nenhum build registrado.\n"
                            + "Inicie um build informando contexto, Dockerfile e tag.")
            items: backend.builds.items
            screenState: backend.builds.loading ? "loading"
                         : backend.builds.items.length > 0 ? "ready"
                         : backend.builds.lastError.length > 0 ? "error" : "empty"
            errorText: backend.builds.lastError
            retrying: backend.builds.loading
            onRetryRequested: backend.builds.refresh()

            selection: buildSelection
            idKey: "id"
            columns: {
                const base = [
                    { key: "imageRef", label: "IMAGEM", width: 0 },
                    { key: "status", label: "STATUS", width: compact ? 54 : 80, format: Theme.stateLabel },
                    { key: "duration", label: "DURAÇÃO", width: compact ? 52 : 70 },
                    { key: "trigger", label: "ORIGEM", width: compact ? 50 : 60 }
                ]
                if (!compact && buildsView.hasPlatforms)
                    base.push({ key: "platforms", label: "PLATAFORMAS", width: 120 })
                return base
            }
        }

        Rectangle {
            Layout.fillWidth: true
            Layout.minimumWidth: compact ? 240 : 320
            Layout.fillHeight: true
            color: Theme.bgSurface
            radius: Theme.radiusLg
            border.width: 1
            border.color: Theme.border
            clip: true

            ColumnLayout {
                anchors.fill: parent
                spacing: 0

                RowLayout {
                    Layout.fillWidth: true
                    Layout.preferredHeight: 44
                    Layout.leftMargin: 14
                    Layout.rightMargin: 14
                    spacing: 8

                    Text {
                        Layout.fillWidth: true
                        text: backend.builds.activeBuildId.length > 0
                              ? backend.builds.activeBuildId : qsTr("Log do build")
                        color: Theme.textPrimary
                        font.family: Theme.fontFamily
                        font.pixelSize: Theme.fontBody
                        font.weight: Font.DemiBold
                        elide: Text.ElideMiddle
                    }

                    AppBadge {
                        visible: backend.builds.buildActive
                        text: qsTr("em execução")
                        tone: "accent"
                    }
                }

                Rectangle {
                    Layout.fillWidth: true
                    Layout.preferredHeight: 1
                    color: Theme.border
                }

                ListView {
                    id: buildLogView
                    Layout.fillWidth: true
                    Layout.fillHeight: true
                    clip: true
                    model: backend.builds.logLines
                    ScrollBar.vertical: ScrollBar {}

                    delegate: Text {
                        width: ListView.view.width
                        text: modelData
                        color: Theme.textSecondary
                        font.family: Theme.monoFamily
                        font.pixelSize: Theme.fontMeta
                        textFormat: Text.PlainText
                        wrapMode: Text.WrapAnywhere
                        padding: 10
                    }

                    Connections {
                        target: backend.builds
                        function onLogLinesChanged() {
                            buildLogView.positionViewAtEnd()
                        }
                    }

                    Text {
                        anchors.centerIn: parent
                        width: parent.width - 40
                        horizontalAlignment: Text.AlignHCenter
                        visible: buildLogView.count === 0
                        text: qsTr("Inicie um build informando contexto, Dockerfile e tag.")
                        color: Theme.textTertiary
                        font.family: Theme.fontFamily
                        font.pixelSize: Theme.fontMeta
                        wrapMode: Text.WordWrap
                    }
                }
            }
        }
    }

    AppModal {
        id: buildDialog
        title: qsTr("Novo build")
        modal: true
        width: 560
        anchors.centerIn: parent
        background: Rectangle {
            color: Theme.bgSurface
            radius: Theme.radiusLg
            border.width: 1
            border.color: Theme.border
        }
        contentItem: ColumnLayout {
            spacing: 8

            GridLayout {
                columns: 2
                Layout.fillWidth: true
                columnSpacing: 10
                rowSpacing: 6

                Text { text: qsTr("Contexto"); color: Theme.textSecondary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontMeta }
                AppPathField {
                    id: buildContext
                    Layout.fillWidth: true
                    title: qsTr("Contexto do build")
                    mode: "directory"
                    placeholderText: "/home/usuario/projeto"
                }

                Text { text: qsTr("Dockerfile"); color: Theme.textSecondary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontMeta }
                AppInput {
                    id: buildDockerfile
                    Layout.fillWidth: true
                    placeholderText: "Dockerfile"
                }

                Text { text: qsTr("Tag"); color: Theme.textSecondary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontMeta }
                AppInput {
                    id: buildTag
                    Layout.fillWidth: true
                    placeholderText: qsTr("minha-imagem:latest")
                }

                Text { text: qsTr("Argumentos de build"); color: Theme.textSecondary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontMeta }
                AppInput {
                    id: buildArgs
                    Layout.fillWidth: true
                    placeholderText: "A=B, C=D"
                }

                Text { text: qsTr("Plataformas"); color: Theme.textSecondary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontMeta }
                AppInput {
                    id: buildPlatform
                    Layout.fillWidth: true
                    placeholderText: qsTr("linux/amd64,linux/arm64 (opcional)")
                }
            }

            Text {
                Layout.fillWidth: true
                text: qsTr("Uma plataforma usa o Libpod. Duas ou mais criam uma manifest list "
                           + "via CLI do Podman; arquiteturas estrangeiras exigem binfmt.")
                color: Theme.textTertiary
                font.family: Theme.fontFamily
                font.pixelSize: Theme.fontMicro
                wrapMode: Text.WordWrap
            }
        }
        footer: AppFooter {
            Item { Layout.fillWidth: true }
            AppButton {
                text: qsTr("Cancelar")
                variant: "secondary"
                onClicked: buildDialog.close()
            }
            AppButton {
                text: qsTr("Buildar")
                variant: "primary"
                enabled: buildContext.text.length > 0 && buildTag.text.length > 0
                         && !backend.builds.buildActive
                onClicked: {
                    backend.builds.startBuild({
                        contextPath: buildContext.text,
                        dockerfile: buildDockerfile.text,
                        tag: buildTag.text,
                        buildArgsText: buildArgs.text,
                        platforms: buildPlatform.text
                    })
                    buildDialog.close()
                }
            }
        }
    }

    Component.onCompleted: backend.builds.refresh()
}

# ---------------------------------------------------------------------------
# PodStack.Pages — telas do app
# ---------------------------------------------------------------------------
qt_add_library(podstack_qml_pages STATIC)

# ContainerGroups.js entra como recurso, não como QML_FILES: em QML_FILES ele
# vira script do qmldir, e o Qt 6.4 recusa a segunda importação de PodStack.Pages
# (o qmldir do módulo PodStack já importa, e o Main.qml repete) com
# "PodStack.Pages is ambiguous". O caminho no qrc continua o mesmo.
set_source_files_properties(containers/ContainerGroups.js
    PROPERTIES QT_RESOURCE_ALIAS "containers/ContainerGroups.js")

qt_add_qml_module(podstack_qml_pages
    URI PodStack.Pages
    VERSION 1.0
    RESOURCE_PREFIX "/qt/qml"
    IMPORTS PodStack.Design
    RESOURCES
        containers/ContainerGroups.js
    QML_FILES
        containers/ContainersPage.qml
        containers/detail/ContainerDetail.qml
        containers/detail/DetailSectionTitle.qml
        containers/detail/DetailInfoRow.qml
        containers/detail/DetailMetricCard.qml
        containers/detail/ContainerMetricsGrid.qml
        containers/detail/OverviewTab.qml
        containers/detail/StatsTab.qml
        containers/detail/LogsTab.qml
        containers/detail/InfoTab.qml
        containers/detail/EnvironmentTab.qml
        containers/detail/NetworksTab.qml
        containers/detail/VolumesTab.qml
        containers/detail/FilesTab.qml
        containers/detail/TerminalTab.qml
        containers/detail/InspectTab.qml
        images/ImagesPage.qml
        volumes/VolumesPage.qml
        networks/NetworksPage.qml
        pods/PodsPage.qml
        machines/MachinesPage.qml
        machines/MachineInspector.qml
        machines/MachineCatalog.qml
        machines/MachineCreateDialog.qml
        machines/MachineExportDialog.qml
        machines/MachineCloneDialog.qml
        machines/MachinePortsDialog.qml
        machines/MachineSerialDialog.qml
        machines/MachineUsbDialog.qml
        machines/MachineResourcesDialog.qml
        machines/MachineSnapshotsDialog.qml
        machines/MachineFilesView.qml
        machines/MachineDeleteDialog.qml
        machines/MachineImportDialog.qml
        machines/MachineRenameDialog.qml
        machines/InfoTab.qml
        machines/LogsTab.qml
        machines/StatsTab.qml
        machines/TerminalTab.qml
        machines/FilesTab.qml
        machines/InspectorMetricCard.qml
        machines/InspectorChartBox.qml
        compose/ComposePage.qml
        builds/BuildsPage.qml
        kubernetes/KubernetesPage.qml
)

target_link_libraries(podstack_qml_pages PUBLIC podstack_qml_design)

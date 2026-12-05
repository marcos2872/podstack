// SPDX-License-Identifier: GPL-3.0-or-later
#include "core/config/Config.h"
#include "core/logging/Logging.h"
#include "gui/app/Autostart.h"
#include "gui/app/MainWindow.h"
#include "gui/app/SingleInstance.h"
#include "gui/app/Translation.h"
#include "gui/app/UnixSignals.h"
#include "gui/app/notifications/Notifications.h"
#include "gui/app/tray/Tray.h"
#include "gui/controllers/Backend.h"
#include "gui/models/ContainerListModel.h"

#include <QApplication>
#include <QCommandLineOption>
#include <QCommandLineParser>
#include <QIcon>
#include <QQuickStyle>
#include <QStyleFactory>

#include <QtQml/qqmlextensionplugin.h>
#include <qqml.h>

Q_IMPORT_QML_PLUGIN(PodStackPlugin)

int main(int argc, char *argv[])
{
    QApplication app(argc, argv);
    // Fusion: a decoração, os menus e os diálogos nativos passam a seguir a
    // paleta do app em vez do estilo do desktop (Adwaita abria a janela clara).
    QApplication::setStyle(QStyleFactory::create(QStringLiteral("Fusion")));
    QGuiApplication::setApplicationName(QStringLiteral("PodStack"));
    QGuiApplication::setOrganizationName(QStringLiteral("PodStack"));
    QGuiApplication::setApplicationVersion(QStringLiteral(PODSTACK_VERSION));
    QGuiApplication::setDesktopFileName(QStringLiteral("dev.podstack.PodStack"));
    PodStack::Logging::init(false);

    const QString language =
        PodStack::Config::load().get(QStringLiteral("app.language")).toString();
    if (!PodStack::installTranslation(&app, language)) {
        qWarning("podstack-gui: catálogo de tradução %s não carregou.", qUtf8Printable(language));
    }

    QCommandLineParser parser;
    parser.setApplicationDescription(QStringLiteral("PodStack"));
    parser.addHelpOption();
    parser.addOption(
        QCommandLineOption(QStringLiteral("hidden"), QStringLiteral("Inicia apenas na bandeja.")));
    parser.addOption(QCommandLineOption(QStringLiteral("quit"),
                                        QStringLiteral("Encerra a instância em execução.")));
    parser.addOption(
        QCommandLineOption(QStringLiteral("relaunch"), QStringLiteral("Reabre após um update.")));
    parser.process(app);

    PodStack::SingleInstance singleInstance;
    const bool startHidden = parser.isSet(QStringLiteral("hidden"));
    const bool requestQuit = parser.isSet(QStringLiteral("quit"));

    QString instanceError;
    const QString command =
        requestQuit ? QStringLiteral("quit") : (startHidden ? QString() : QStringLiteral("show"));
    if (!singleInstance.start(command, &instanceError)) {
        if (!instanceError.isEmpty()) {
            qWarning("podstack-gui: %s", qUtf8Printable(instanceError));
            return 1;
        }
        return 0;
    }
    if (requestQuit) {
        return 0;
    }

    QQuickStyle::setStyle(QStringLiteral("Basic"));

    qmlRegisterType<PodStack::ContainerListModel>("PodStack", 1, 0, "ContainerListModel");

    PodStack::Autostart::syncFromConfig();

    PodStack::Backend backend;
    QObject::connect(backend.settings(), &PodStack::SettingsController::valuesChanged, &app,
                     []() { PodStack::Logging::reload(); });
    PodStack::TrayController tray;
    PodStack::NotificationService notifications;
    notifications.setTrayIcon(tray.trayIcon());

    QObject::connect(backend.containers(), &PodStack::ContainerController::itemsChanged, &tray,
                     [&backend, &tray]() { tray.setContainers(backend.containers()->items()); });
    QObject::connect(&backend, &PodStack::Backend::stateChanged, &tray, [&backend, &tray]() {
        tray.setConnected(backend.connected());
        tray.setSetupPending(backend.setup()->pending());
    });
    QObject::connect(backend.setup(), &PodStack::SetupController::changed, &tray,
                     [&backend, &tray]() { tray.setSetupPending(backend.setup()->pending()); });
    QObject::connect(backend.machines(), &PodStack::MachineController::itemsChanged, &tray,
                     [&backend, &tray]() { tray.setMachines(backend.machines()->items()); });
    QObject::connect(backend.k8s(), &PodStack::K8sController::changed, &tray,
                     [&backend, &tray]() { tray.setKubernetes(backend.k8s()->enabled()); });
    QObject::connect(backend.compose(), &PodStack::ComposeController::itemsChanged, &tray,
                     [&backend, &tray]() { tray.setComposeProjects(backend.compose()->items()); });
    QObject::connect(
        backend.containers(), &PodStack::ControllerBase::actionStateChanged, &tray,
        [&backend, &tray]() { tray.setActionActive(backend.containers()->actionActive()); });
    QObject::connect(&tray, &PodStack::TrayController::containerActionRequested, &backend,
                     [&backend](const QString &action, const QString &id) {
                         backend.containers()->lifecycle(action, id);
                     });
    QObject::connect(&tray, &PodStack::TrayController::composeActionRequested, &backend,
                     [&backend](const QString &action, const QString &path) {
                         if (action == QStringLiteral("start")) {
                             backend.compose()->composeStart(path, QString());
                         } else if (action == QStringLiteral("stop")) {
                             backend.compose()->composeStop(path, QString());
                         } else if (action == QStringLiteral("restart")) {
                             backend.compose()->composeRestart(path, QString());
                         }
                     });
    QObject::connect(&tray, &PodStack::TrayController::refreshRequested, &backend,
                     &PodStack::Backend::refresh);
    QObject::connect(backend.settings(), &PodStack::SettingsController::valuesChanged, &tray,
                     &PodStack::TrayController::reloadConfig);
    QObject::connect(&tray, &PodStack::TrayController::machineActionRequested, &backend,
                     [&backend](const QString &action, const QString &id) {
                         backend.machines()->lifecycle(action, id);
                     });
    QObject::connect(&tray, &PodStack::TrayController::machineSshRequested, &backend,
                     [&backend](const QString &id) { backend.machines()->openSsh(id); });
    QObject::connect(&backend, &PodStack::Backend::containerEvent, &notifications,
                     &PodStack::NotificationService::notifyContainerEvent);
    QObject::connect(&tray, &PodStack::TrayController::updateCheckRequested, &backend,
                     [&backend]() { backend.updates()->check(true); });
    QObject::connect(backend.updates(), &PodStack::UpdateController::available, &notifications,
                     [&notifications](const QVariantMap &release) {
                         notifications.notifyUpdate(
                             release.value(QStringLiteral("latestVersion")).toString(),
                             release.value(QStringLiteral("channel")).toString(),
                             release.value(QStringLiteral("releaseUrl")).toString());
                     });
    QObject::connect(backend.updates(), &PodStack::UpdateController::checkFailed, &notifications,
                     &PodStack::NotificationService::notifyUpdateError);
    QObject::connect(backend.system(), &PodStack::SystemController::diskLow, &notifications,
                     &PodStack::NotificationService::notifyDiskLow);
    tray.setConnected(backend.connected());
    tray.setSetupPending(backend.setup()->pending());
    tray.setComposeProjects(backend.compose()->items());
    tray.setMachines(backend.machines()->items());
    tray.setKubernetes(backend.k8s()->enabled());
    tray.setActionActive(backend.actionActive());

    // A dock usa o ícone do desktop entry via app_id; em dev (sem o pacote
    // instalado) o fallback é o ícone do app embutido no recurso do QML, não
    // o ícone da bandeja (que carrega o ponto de status).
    QIcon appIcon =
        QIcon::fromTheme(QStringLiteral("dev.podstack.PodStack"),
                         QIcon(QStringLiteral(":/qt/qml/PodStack/assets/podstack-icon.svg")));
    if (appIcon.isNull()) {
        appIcon = tray.icon();
    }
    QGuiApplication::setWindowIcon(appIcon);

    PodStack::MainWindow window(&backend, &tray, &notifications, &singleInstance, startHidden);
    QObject::connect(&tray, &PodStack::TrayController::openViewRequested, &window,
                     &PodStack::MainWindow::openSection);
    QObject::connect(&tray, &PodStack::TrayController::machineOpenRequested, &window,
                     [&window](const QString &id) { window.openMachineDetail(id); });
    // O QQuickWidget pode carregar de forma assíncrona (especialmente com QML
    // cache frio no CI); só falhe se o carregamento terminou em erro.
    if (window.qmlFailed()) {
        qWarning("podstack-gui: falha ao carregar a UI: %s",
                 qPrintable(window.qmlErrors().join(QStringLiteral(" | "))));
        return 1;
    }

    QObject::connect(&tray, &PodStack::TrayController::quitRequested, &app,
                     &QCoreApplication::quit);
    QObject::connect(&singleInstance, &PodStack::SingleInstance::quitRequested, &app,
                     &QCoreApplication::quit);

    // O systemd encerra a GUI com SIGTERM no update; salva o UiState antes de
    // sair para a janela reabrir na mesma seção/aba.
    QString signalError;
    if (!PodStack::installTerminationHandler(
            &app,
            [&window, &app]() {
                window.prepareForExit();
                app.quit();
            },
            &signalError)) {
        qWarning("podstack-gui: %s", qUtf8Printable(signalError));
    }

    return app.exec();
}

// SPDX-License-Identifier: GPL-3.0-or-later
#pragma once

#include <QLoggingCategory>
#include <QPalette>

Q_DECLARE_LOGGING_CATEGORY(lcGui)

namespace PodStack {

/// Paleta do Qt (decoração da janela, dock do terminal, menus e diálogos
/// nativos) derivada dos tokens do tema. O QML pinta a UI; sem esta paleta o
/// Qt continuava claro e a decoração aparecia como moldura branca em volta de
/// uma janela escura.
QPalette buildAppPalette(bool dark);

/// Tema inicial, antes de o QML resolver `app.theme`: lê a configuração e, em
/// `system`, a preferência do desktop.
bool resolveInitialDarkTheme();

} // namespace PodStack

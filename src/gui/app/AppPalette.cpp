// SPDX-License-Identifier: GPL-3.0-or-later
#include "gui/app/AppPalette.h"

#include "core/config/Config.h"

#include <QColor>
#include <QGuiApplication>
#include <QStyleHints>

Q_LOGGING_CATEGORY(lcGui, "podstack.gui")

namespace PodStack {
namespace {

QColor hex(const char *value)
{
    return QColor::fromString(QString::fromLatin1(value));
}

} // namespace

QPalette buildAppPalette(bool dark)
{
    QPalette pal;
    if (dark) {
        pal.setColor(QPalette::Window, hex("#080a0f"));
        pal.setColor(QPalette::WindowText, hex("#e7eaf0"));
        pal.setColor(QPalette::Base, hex("#0e1118"));
        pal.setColor(QPalette::AlternateBase, hex("#12161f"));
        pal.setColor(QPalette::Text, hex("#e7eaf0"));
        pal.setColor(QPalette::Button, hex("#12161f"));
        pal.setColor(QPalette::ButtonText, hex("#e7eaf0"));
        pal.setColor(QPalette::ToolTipBase, hex("#171c27"));
        pal.setColor(QPalette::ToolTipText, hex("#e7eaf0"));
        pal.setColor(QPalette::PlaceholderText, hex("#7a8396"));
        pal.setColor(QPalette::Link, hex("#818cf8"));
        pal.setColor(QPalette::Mid, hex("#1d2330"));
        pal.setColor(QPalette::Midlight, hex("#2a3242"));
        pal.setColor(QPalette::Dark, hex("#0a0c11"));
        pal.setColor(QPalette::Disabled, QPalette::WindowText, hex("#4d5668"));
        pal.setColor(QPalette::Disabled, QPalette::Text, hex("#4d5668"));
        pal.setColor(QPalette::Disabled, QPalette::ButtonText, hex("#4d5668"));
    } else {
        pal.setColor(QPalette::Window, hex("#f5f6fa"));
        pal.setColor(QPalette::WindowText, hex("#171a22"));
        pal.setColor(QPalette::Base, hex("#ffffff"));
        pal.setColor(QPalette::AlternateBase, hex("#f7f8fc"));
        pal.setColor(QPalette::Text, hex("#171a22"));
        pal.setColor(QPalette::Button, hex("#eef0f7"));
        pal.setColor(QPalette::ButtonText, hex("#171a22"));
        pal.setColor(QPalette::ToolTipBase, hex("#ffffff"));
        pal.setColor(QPalette::ToolTipText, hex("#171a22"));
        pal.setColor(QPalette::PlaceholderText, hex("#667085"));
        pal.setColor(QPalette::Link, hex("#4f46e5"));
        pal.setColor(QPalette::Mid, hex("#e4e7ef"));
        pal.setColor(QPalette::Midlight, hex("#eef0f7"));
        pal.setColor(QPalette::Dark, hex("#d3d8e4"));
        pal.setColor(QPalette::Disabled, QPalette::WindowText, hex("#aab1c0"));
        pal.setColor(QPalette::Disabled, QPalette::Text, hex("#aab1c0"));
        pal.setColor(QPalette::Disabled, QPalette::ButtonText, hex("#aab1c0"));
    }
    pal.setColor(QPalette::Highlight, hex("#5b5ee8"));
    pal.setColor(QPalette::HighlightedText, hex("#ffffff"));
    return pal;
}

bool resolveInitialDarkTheme()
{
    const QString mode = Config::load().get(QStringLiteral("app.theme")).toString();
    if (mode == QStringLiteral("dark")) {
        return true;
    }
    if (mode == QStringLiteral("light")) {
        return false;
    }
#if QT_VERSION >= QT_VERSION_CHECK(6, 5, 0)
    const Qt::ColorScheme scheme = QGuiApplication::styleHints()->colorScheme();
    if (scheme != Qt::ColorScheme::Unknown) {
        return scheme == Qt::ColorScheme::Dark;
    }
#endif
    return QGuiApplication::palette().color(QPalette::Window).lightness() < 128;
}

} // namespace PodStack

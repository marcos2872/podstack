// SPDX-License-Identifier: GPL-3.0-or-later

#include "core/helper/HelperClient.h"

#include "core/helper/DbusUtils.h"

#include <QDBusConnection>
#include <QDBusConnectionInterface>
#include <QDBusInterface>
#include <QDBusMessage>
#include <QVariantMap>

namespace PodStack {
namespace {

constexpr auto kHelperService = "dev.podstack.Helper1";
constexpr auto kHelperPath = "/dev/podstack/Helper1";
constexpr auto kHelperInterface = "dev.podstack.Helper1";

thread_local uint t_callerPid = 0;

} // namespace

void setHelperCallerPid(uint pid)
{
    t_callerPid = pid;
}

uint helperCallerPid()
{
    return t_callerPid;
}

bool HelperClient::available() const
{
    QDBusConnectionInterface *bus = QDBusConnection::systemBus().interface();
    if (!bus) {
        return false;
    }
    return bus->isServiceRegistered(QString::fromLatin1(kHelperService)).value();
}

bool HelperClient::call(const QString &method, const QVariantList &arguments, QString *error,
                        int timeoutMs) const
{
    QVariantMap reply;
    const bool ok = callMap(method, arguments, &reply, error, timeoutMs);
    if (!ok && error && error->isEmpty()) {
        const QString message = reply.value(QStringLiteral("message")).toString();
        *error = message.isEmpty() ? QStringLiteral("O helper recusou a operação.") : message;
    }
    return ok;
}

bool HelperClient::callMap(const QString &method, const QVariantList &arguments, QVariantMap *reply,
                           QString *error, int timeoutMs) const
{
    if (error) {
        *error = {};
    }
    if (reply) {
        reply->clear();
    }

    QDBusInterface interface(QString::fromLatin1(kHelperService),
                             QString::fromLatin1(kHelperPath),
                             QString::fromLatin1(kHelperInterface),
                             QDBusConnection::systemBus());
    if (!interface.isValid()) {
        if (error) {
            *error = QStringLiteral("helper indisponível: %1")
                         .arg(QDBusConnection::systemBus().lastError().message());
        }
        return false;
    }

    interface.setTimeout(timeoutMs);
    // Todo método que autoriza declara `callerPid` como último parâmetro e o
    // D-Bus casa a assinatura exata: só anexamos quando há PID (chamada vinda do
    // daemon). Sem PID, GUI/CLI dentro da sessão mantêm a assinatura antiga e
    // continuam funcionando com um helper mais velho.
    QVariantList effectiveArguments = arguments;
    const uint callerPid = helperCallerPid();
    if (callerPid != 0) {
        effectiveArguments.append(QVariant::fromValue<uint>(callerPid));
    }
    const QDBusMessage message =
        interface.callWithArgumentList(QDBus::Block, method, effectiveArguments);
    if (message.type() == QDBusMessage::ErrorMessage) {
        if (error) {
            *error = message.errorMessage();
        }
        return false;
    }

    const QVariantMap values = DbusUtils::variantMapFromReply(message.arguments().value(0));
    if (reply) {
        *reply = values;
    }
    const bool ok = values.value(QStringLiteral("ok")).toBool();
    if (!ok && error) {
        const QString text = values.value(QStringLiteral("message")).toString();
        *error = text.isEmpty() ? QStringLiteral("O helper recusou a operação.") : text;
    }
    return ok;
}

} // namespace PodStack

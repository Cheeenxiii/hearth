#pragma once

#include <QtCore/QObject>
#include <QtCore/QTimer>
#include <QtCore/QTranslator>
#include <QtQml/QQmlEngine>
#include <QtQuick/QQuickView>

#include <rust/cxx.h>

#include "hearth-shell-client/shell_client.h"

#include <cstdint>
#include <map>
#include <memory>

class QScreen;

namespace hearth {

class ShellProtocol;

// The Qt side of a program in the shell's place: the hearth_shell_v1
// connection, a window with the home role on every output, keyboard input and
// the watchdog timer.
class WindowHost : public QObject
{
    Q_OBJECT

public:
    explicit WindowHost(ShellClient &client);
    ~WindowHost() override;

    // Binds hearth_shell_v1 on Qt's own Wayland connection; false when the
    // platform is not Wayland or the compositor does not offer the global.
    bool bind();
    // Loads the window of the primary output, this one of the QML module, in
    // this language. Every window gets the properties `controller`, the client,
    // and `primary`.
    bool load(::rust::Str module, ::rust::Str window, ::rust::Str locale,
              ::rust::Slice<const std::uint8_t> translation);
    // Pings the service manager's watchdog every intervalMs.
    void startWatchdog(std::int32_t intervalMs);

protected:
    bool eventFilter(QObject *watched, QEvent *event) override;

private:
    friend class ShellProtocol;

    bool prepare(QQuickView &window, bool primary);
    // Shows the windows once the client has something to show, one on each
    // output.
    void place();

    ShellClient &m_client;
    std::unique_ptr<ShellProtocol> m_protocol;
    QString m_module;
    QString m_window;
    QTranslator m_translator;
    QQmlEngine m_engine;
    QQuickView m_primary;
    // On every enabled output but the primary one.
    std::map<QScreen *, std::unique_ptr<QQuickView>> m_others;
    QTimer m_watchdog;
    // The client has something to show.
    bool m_showing = false;
    // The connector of the primary output, once there is one.
    QString m_primaryOutput;
};

std::unique_ptr<WindowHost> newWindowHost(ShellClient &client);

} // namespace hearth

#pragma once

#include <QtCore/QObject>
#include <QtCore/QPointer>
#include <QtCore/QTimer>
#include <QtGui/QScreen>
#include <QtQml/QQmlEngine>
#include <QtQuick/QQuickView>

#include <cstdint>
#include <memory>

struct wl_output;

namespace hearth {

class ShellController;
class ShellProtocol;

// The Qt side of the shell: the hearth_shell_v1 connection, the home,
// HOME menu and notice windows, keyboard input, the tick timer and the
// watchdog timer. It holds no application state; it forwards events to the
// controller and carries out the display effects the controller signals,
// once the controller has returned from the input that caused them.
class ShellHost : public QObject
{
    Q_OBJECT

public:
    explicit ShellHost(ShellController &controller);
    ~ShellHost() override;

    // Binds hearth_shell_v1 on Qt's own Wayland connection; false when the
    // platform is not Wayland or the compositor does not offer the global.
    bool bind();
    // Loads the views and gives their windows a role. The home window shows
    // once the compositor names the primary output; readiness is reported
    // once its first frame is swapped.
    bool load();
    // Pings the service manager's watchdog every intervalMs.
    void startWatchdog(std::int32_t intervalMs);

protected:
    bool eventFilter(QObject *watched, QEvent *event) override;

private Q_SLOTS:
    void hideMenu();
    void hideNotices();

private:
    friend class ShellProtocol;

    bool prepare(QQuickView &view, const char *component, std::uint32_t role);
    void setPrimaryOutput(::wl_output *output);
    void showMenu(bool mapped);
    void showNotices(bool mapped);
    void showLayer(QQuickView &layer);

    ShellController &m_controller;
    std::unique_ptr<ShellProtocol> m_protocol;
    QQmlEngine m_engine;
    QQuickView m_home;
    // An overlay toplevel.
    QQuickView m_menu;
    QQuickView m_notices;
    QTimer m_tick;
    QTimer m_watchdog;
    QPointer<QScreen> m_primary;
    bool m_loaded = false;
    // As last requested; the windows stay until the panel is out and the
    // last notice has faded.
    bool m_menuMapped = false;
    bool m_noticesMapped = false;
};

std::unique_ptr<ShellHost> newShellHost(ShellController &controller);

} // namespace hearth

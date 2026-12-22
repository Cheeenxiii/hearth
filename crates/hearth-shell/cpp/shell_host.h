#pragma once

#include <QtCore/QObject>
#include <QtCore/QTimer>
#include <QtCore/QTranslator>
#include <QtQml/QQmlEngine>
#include <QtQuick/QQuickView>

#include <rust/cxx.h>

#include <cstdint>
#include <map>
#include <memory>

class QScreen;

namespace hearth {

class ShellController;
class ShellProtocol;
struct Finds;

namespace Shell {
enum class DisplayLight : std::int32_t;
}

// The Qt side of the shell: the hearth_shell_v1 connection, the home,
// companion, HOME menu, no-controller and notice windows, the translation in use, keyboard
// input, the tick timer and the watchdog timer. It holds no application
// state; it forwards events to the controller and carries out the display
// effects the controller signals, once the controller has returned from the
// input that caused them.
class ShellHost : public QObject
{
    Q_OBJECT

public:
    ShellHost(ShellController &controller, ::rust::Box<Finds> finds);
    ~ShellHost() override;

    // Binds hearth_shell_v1 on Qt's own Wayland connection; false when the
    // platform is not Wayland or the compositor does not offer the global.
    bool bind();
    // Loads the views and gives their windows a role. The home window shows
    // once there is a primary output; readiness is reported once its first
    // frame is swapped.
    bool load();
    // Pings the service manager's watchdog every intervalMs.
    void startWatchdog(std::int32_t intervalMs);

protected:
    bool eventFilter(QObject *watched, QEvent *event) override;

private Q_SLOTS:
    void hideMenu();
    void hideNoController();
    void hideNotices();

private:
    friend class ShellProtocol;

    bool prepare(QQuickView &view, const char *component, std::uint32_t role);
    void applyLanguage();
    void showHome();
    void setSecondaryOutputs(const QStringList &connectors);
    void placeCompanions();
    void lightDisplay(std::uint32_t display, Shell::DisplayLight light, bool undimmed);
    void lightScreens();
    void showMenu(bool mapped);
    void showNoController(bool mapped);
    void showNotices(bool mapped);

    ShellController &m_controller;
    std::unique_ptr<ShellProtocol> m_protocol;
    QTranslator m_translator;
    QQmlEngine m_engine;
    QQuickView m_home;
    // An overlay toplevel.
    QQuickView m_menu;
    // Another, over the menu.
    QQuickView m_noController;
    QQuickView m_notices;
    // A home toplevel on every enabled output but the primary one.
    std::map<QScreen *, std::unique_ptr<QQuickView>> m_companions;
    // The connectors of those outputs.
    QStringList m_secondaryOutputs;
    // The light asked of a display, by its connector, until Qt has its
    // screen: an output is announced as enabled before Qt has bound it.
    struct Light
    {
        Shell::DisplayLight light;
        bool undimmed;
    };
    std::map<QString, Light> m_lights;
    QTimer m_tick;
    QTimer m_watchdog;
    bool m_hasOutput = false;
    bool m_loaded = false;
    // As last requested; the windows stay until the panel is out, and the
    // card and the last notice have faded.
    bool m_menuMapped = false;
    bool m_noControllerMapped = false;
    bool m_noticesMapped = false;
};

std::unique_ptr<ShellHost> newShellHost(ShellController &controller, ::rust::Box<Finds> finds);

} // namespace hearth

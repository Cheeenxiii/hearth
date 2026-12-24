#pragma once

#include "hearth-shell/home_window.h"

#include <QtCore/QList>
#include <QtCore/QObject>
#include <QtCore/QStringList>
#include <QtCore/QTimer>
#include <QtCore/QTranslator>
#include <QtCore/QVariantMap>
#include <QtQml/QQmlEngine>
#include <QtQuick/QQuickView>

#include <rust/cxx.h>

#include <cstdint>
#include <map>
#include <memory>

class QScreen;

namespace hearth {

class IdleProtocol;
class ProgramKeyboard;
class ShellController;
class ShellProtocol;
struct Covers;

namespace Shell {
enum class DisplayLight : std::int32_t;
}

// The Qt side of the shell: the hearth_shell_v1 connection, the home,
// companion, quick access, no-controller, keyboard and notice windows, the translation in
// use, keyboard input, the tick timer and the watchdog timer. It holds no
// application state; it forwards events to the controller and carries out the
// display effects the controller signals, once the controller has returned
// from the input that caused them.
class ShellHost : public QObject
{
    Q_OBJECT

public:
    ShellHost(ShellController &controller, ::rust::Box<Covers> covers);
    ~ShellHost() override;

    // Binds hearth_shell_v1 on Qt's own Wayland connection; false when the
    // platform is not Wayland or the compositor does not offer the global.
    bool bind();
    // Loads the boot scene, which shows once the compositor has told what the
    // outputs hold; the first screen loads once the library is open.
    // Readiness is reported once a frame with it is swapped.
    bool load();
    // Pings the service manager's watchdog every intervalMs.
    void startWatchdog(std::int32_t intervalMs);

protected:
    bool eventFilter(QObject *watched, QEvent *event) override;

private Q_SLOTS:
    void hideMenu();
    void hideNoController();
    void hideNotices();
    void hideKeyboard();
    // Fingers beside the keys reach the program.
    void maskKeyboard();

private:
    friend class ShellProtocol;

    bool prepare(QQuickView &view, const char *component, std::uint32_t role,
                 QVariantMap properties = {});
    // A home window, on the primary output or beside it.
    bool prepareHome(HomeWindow &window, bool primary);
    // The library is open: loads the first screen and the layers.
    void open();
    // Ends the process at once, with an error. The windows are not
    // destroyed, so the compositor retains what they show for the next shell.
    [[noreturn]] void fail();
    // Every event the compositor sends on bind has arrived; a game may be in
    // front.
    void described(bool gameInFront);
    void homePrepared();
    // Whether this window can show on this output: once the first screen is
    // ready, when it is prepared; before that, only for the boot scene, which
    // neither replaces a retained frame nor waits under a game.
    bool isDue(const HomeWindow &window, const QString &output) const;
    void applyLanguage();
    void showHome();
    void setSecondaryOutputs(const QStringList &connectors);
    void placeCompanions();
    void lightDisplay(std::uint32_t display, Shell::DisplayLight light, bool undimmed);
    void lightScreens();
    void showMenu(bool mapped);
    void showNoController(bool mapped);
    void showNotices(bool mapped);
    void showKeyboard(bool mapped);
    // Sends the program what the player typed, once no layer of the shell that
    // slides out has the keyboard focus.
    void sendTyped();

    ShellController &m_controller;
    std::unique_ptr<ShellProtocol> m_protocol;
    std::unique_ptr<IdleProtocol> m_idle;
    std::unique_ptr<ProgramKeyboard> m_programKeyboard;
    QTranslator m_translator;
    QQmlEngine m_engine;
    HomeWindow m_home;
    // An overlay toplevel.
    QQuickView m_menu;
    // Another, over the menu.
    QQuickView m_noController;
    QQuickView m_notices;
    // Over a program.
    QQuickView m_keyboard;
    // A home toplevel on every enabled output but the primary one.
    std::map<QScreen *, std::unique_ptr<HomeWindow>> m_companions;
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
    // Connectors: the primary output, once there is one, and those that held
    // a retained frame when the shell started.
    QString m_primaryOutput;
    QStringList m_retainedOutputs;
    bool m_described = false;
    bool m_gameInFront = false;
    bool m_loaded = false;
    bool m_open = false;
    bool m_firstScreenReady = false;
    // As last requested; the windows stay until the panel is out, and the
    // card and what the notice layer shows have faded.
    bool m_menuMapped = false;
    bool m_noControllerMapped = false;
    bool m_noticesMapped = false;
    bool m_keyboardMapped = false;
    struct Typed
    {
        QString character;
        std::uint32_t code;
        bool shift;
    };
    QList<Typed> m_typed;
};

std::unique_ptr<ShellHost> newShellHost(ShellController &controller, ::rust::Box<Covers> covers);

} // namespace hearth

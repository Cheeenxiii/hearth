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

class RecoveryController;
class RecoveryProtocol;
struct RecoverySetup;

// The Qt side of the recovery client: the hearth_shell_v1 connection, a window
// with the home role on every output, keyboard input and the watchdog timer.
class RecoveryHost : public QObject
{
    Q_OBJECT

public:
    explicit RecoveryHost(RecoveryController &controller);
    ~RecoveryHost() override;

    // Binds hearth_shell_v1 on Qt's own Wayland connection; false when the
    // platform is not Wayland or the compositor does not offer the global.
    bool bind();
    // Loads the window of the primary output, in this language.
    bool load(::rust::Str locale, ::rust::Slice<const std::uint8_t> translation);
    // Pings the service manager's watchdog every intervalMs.
    void startWatchdog(std::int32_t intervalMs);

protected:
    bool eventFilter(QObject *watched, QEvent *event) override;

private:
    friend class RecoveryProtocol;

    bool prepare(QQuickView &window, bool primary);
    // Shows the windows once the controller has something to show, one on
    // each output.
    void place();

    RecoveryController &m_controller;
    std::unique_ptr<RecoveryProtocol> m_protocol;
    QTranslator m_translator;
    QQmlEngine m_engine;
    QQuickView m_primary;
    // On every enabled output but the primary one.
    std::map<QScreen *, std::unique_ptr<QQuickView>> m_others;
    QTimer m_watchdog;
    // The connector of the primary output, once there is one.
    QString m_primaryOutput;
};

std::unique_ptr<RecoveryHost> newRecoveryHost(RecoveryController &controller);
std::unique_ptr<RecoveryController> newRecoveryController(RecoverySetup setup);

} // namespace hearth

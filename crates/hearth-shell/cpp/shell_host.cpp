#include "hearth-shell/shell_host.h"

#include "hearth-shell/controller_factory.h"
#include "hearth-shell/cover_provider.h"
#include "hearth-shell/program_keyboard.h"
#include "hearth-shell/wall_clock.h"
#include "hearth-shell/src/bridge/controller.cxxqt.h"
#include "hearth-shell/src/bridge/host.cxx.h"
#include "hearth-shell/src/bridge/input.cxx.h"

#include <QtCore/QLocale>
#include <QtCore/QLoggingCategory>
#include <QtCore/QPointer>
#include <QtGui/QGuiApplication>
#include <QtGui/QKeyEvent>
#include <QtGui/QScreen>
#include <QtGui/QSurfaceFormat>
#include <QtQml/QQmlError>
#include <QtQuick/QQuickItem>
#include <QtWaylandClient/QWaylandClientExtensionTemplate>
#include <QtWaylandClient/private/qwaylandscreen_p.h>
#include <QtWaylandClient/private/qwaylandwindow_p.h>

#include <algorithm>
#include <cstdlib>
#include <iterator>
#include <map>
#include <utility>

#include "qwayland-ext-idle-notify-v1.h"
#include "qwayland-hearth-shell-v1.h"

namespace hearth {

namespace {

Q_LOGGING_CATEGORY(lcHost, "hearth.shell")

using Protocol = QtWayland::hearth_shell_v1;
using ControllerProtocol = QtWayland::hearth_controller_v1;
using InputProtocol = QtWayland::hearth_controller_input_v1;

static_assert(static_cast<std::uint32_t>(ShellAction::Accept) == Protocol::action_accept);
static_assert(static_cast<std::uint32_t>(ShellAction::Back) == Protocol::action_back);
static_assert(static_cast<std::uint32_t>(ShellAction::Context) == Protocol::action_context);
static_assert(static_cast<std::uint32_t>(ShellAction::Action) == Protocol::action_action);
static_assert(static_cast<std::uint32_t>(ShellAction::Option) == Protocol::action_option);
static_assert(static_cast<std::uint32_t>(ShellAction::Select) == Protocol::action_select);
static_assert(static_cast<std::uint32_t>(ShellAction::Up) == Protocol::action_up);
static_assert(static_cast<std::uint32_t>(ShellAction::Down) == Protocol::action_down);
static_assert(static_cast<std::uint32_t>(ShellAction::Left) == Protocol::action_left);
static_assert(static_cast<std::uint32_t>(ShellAction::Right) == Protocol::action_right);
static_assert(static_cast<std::uint32_t>(ShellAction::L1) == Protocol::action_l1);
static_assert(static_cast<std::uint32_t>(ShellAction::R1) == Protocol::action_r1);
static_assert(static_cast<std::uint32_t>(ShellAction::L2) == Protocol::action_l2);
static_assert(static_cast<std::uint32_t>(ShellAction::R2) == Protocol::action_r2);
static_assert(static_cast<std::uint32_t>(ShellAction::Guide) == Protocol::action_guide);
static_assert(static_cast<std::uint32_t>(ShellAction::Quick) == Protocol::action_quick);
static_assert(static_cast<std::uint32_t>(SystemKey::VolumeUp) == Protocol::system_key_volume_up);
static_assert(static_cast<std::uint32_t>(SystemKey::VolumeDown) == Protocol::system_key_volume_down);
static_assert(static_cast<std::uint32_t>(SystemKey::Power) == Protocol::system_key_power);
static_assert(static_cast<std::uint32_t>(SystemKey::Mute) == Protocol::system_key_mute);
static_assert(static_cast<std::uint32_t>(SystemKey::BrightnessUp) == Protocol::system_key_brightness_up);
static_assert(static_cast<std::uint32_t>(SystemKey::BrightnessDown) == Protocol::system_key_brightness_down);
static_assert(static_cast<std::uint32_t>(Shell::ConfirmChoice::FollowsController) == Protocol::confirm_choice_follow);
static_assert(static_cast<std::uint32_t>(Shell::ConfirmChoice::AlwaysBottom) == Protocol::confirm_choice_bottom);
static_assert(static_cast<std::uint32_t>(Controller::ButtonLabels::Position) == Protocol::button_labels_position);
static_assert(static_cast<std::uint32_t>(Controller::ButtonLabels::Xbox) == Protocol::button_labels_xbox);
static_assert(static_cast<std::uint32_t>(Controller::ButtonLabels::PlayStation) == Protocol::button_labels_playstation);
static_assert(static_cast<std::uint32_t>(Controller::ButtonLabels::Nintendo) == Protocol::button_labels_nintendo);
static_assert(static_cast<std::uint32_t>(Shell::ControllerConnection::UnknownConnection) == ControllerProtocol::connection_type_unknown);
static_assert(static_cast<std::uint32_t>(Shell::ControllerConnection::BuiltIn) == ControllerProtocol::connection_type_built_in);
static_assert(static_cast<std::uint32_t>(Shell::ControllerConnection::Usb) == ControllerProtocol::connection_type_usb);
static_assert(static_cast<std::uint32_t>(Shell::ControllerConnection::Bluetooth) == ControllerProtocol::connection_type_bluetooth);
static_assert(static_cast<std::uint32_t>(GameButton::South) == Protocol::game_button_south);
static_assert(static_cast<std::uint32_t>(GameButton::East) == Protocol::game_button_east);
static_assert(static_cast<std::uint32_t>(GameButton::North) == Protocol::game_button_north);
static_assert(static_cast<std::uint32_t>(GameButton::West) == Protocol::game_button_west);
static_assert(static_cast<std::uint32_t>(GameButton::L1) == Protocol::game_button_l1);
static_assert(static_cast<std::uint32_t>(GameButton::R1) == Protocol::game_button_r1);
static_assert(static_cast<std::uint32_t>(GameButton::L2) == Protocol::game_button_l2);
static_assert(static_cast<std::uint32_t>(GameButton::R2) == Protocol::game_button_r2);
static_assert(static_cast<std::uint32_t>(GameButton::L3) == Protocol::game_button_l3);
static_assert(static_cast<std::uint32_t>(GameButton::R3) == Protocol::game_button_r3);
static_assert(static_cast<std::uint32_t>(GameButton::Select) == Protocol::game_button_select);
static_assert(static_cast<std::uint32_t>(GameButton::Start) == Protocol::game_button_start);
static_assert(static_cast<std::uint32_t>(GameButton::Nothing) == Protocol::game_button_none);
static_assert(static_cast<std::uint32_t>(RawButton::South) == InputProtocol::button_south);
static_assert(static_cast<std::uint32_t>(RawButton::East) == InputProtocol::button_east);
static_assert(static_cast<std::uint32_t>(RawButton::North) == InputProtocol::button_north);
static_assert(static_cast<std::uint32_t>(RawButton::West) == InputProtocol::button_west);
static_assert(static_cast<std::uint32_t>(RawButton::L1) == InputProtocol::button_l1);
static_assert(static_cast<std::uint32_t>(RawButton::R1) == InputProtocol::button_r1);
static_assert(static_cast<std::uint32_t>(RawButton::L3) == InputProtocol::button_l3);
static_assert(static_cast<std::uint32_t>(RawButton::R3) == InputProtocol::button_r3);
static_assert(static_cast<std::uint32_t>(RawButton::Select) == InputProtocol::button_select);
static_assert(static_cast<std::uint32_t>(RawButton::Start) == InputProtocol::button_start);
static_assert(static_cast<std::uint32_t>(RawButton::DpadUp) == InputProtocol::button_dpad_up);
static_assert(static_cast<std::uint32_t>(RawButton::DpadDown) == InputProtocol::button_dpad_down);
static_assert(static_cast<std::uint32_t>(RawButton::DpadLeft) == InputProtocol::button_dpad_left);
static_assert(static_cast<std::uint32_t>(RawButton::DpadRight) == InputProtocol::button_dpad_right);
static_assert(static_cast<std::uint32_t>(RawAxis::LeftX) == InputProtocol::axis_left_x);
static_assert(static_cast<std::uint32_t>(RawAxis::LeftY) == InputProtocol::axis_left_y);
static_assert(static_cast<std::uint32_t>(RawAxis::RightX) == InputProtocol::axis_right_x);
static_assert(static_cast<std::uint32_t>(RawAxis::RightY) == InputProtocol::axis_right_y);
static_assert(static_cast<std::uint32_t>(RawAxis::L2) == InputProtocol::axis_l2);
static_assert(static_cast<std::uint32_t>(RawAxis::R2) == InputProtocol::axis_r2);

} // namespace

// One hearth_controller_v1, whose events go to the controller. The object is
// destroyed once removed, as the protocol asks.
class ControllerProxy : public QtWayland::hearth_controller_v1
{
public:
    ControllerProxy(ShellProtocol &protocol, ShellController &controller,
                    ::hearth_controller_v1 *object, std::uint32_t id)
        : QtWayland::hearth_controller_v1(object)
        , m_protocol(protocol)
        , m_controller(controller)
        , m_id(id)
    {
    }

    ~ControllerProxy() override { destroy(); }

    ControllerProxy(const ControllerProxy &) = delete;
    ControllerProxy &operator=(const ControllerProxy &) = delete;

protected:
    void hearth_controller_v1_name(const QString &name) override;
    void hearth_controller_v1_connection(std::uint32_t connection) override;
    void hearth_controller_v1_device(const QString &syspath) override;
    void hearth_controller_v1_button_labels(std::uint32_t labels) override;
    void hearth_controller_v1_active() override;
    void hearth_controller_v1_player(std::uint32_t number) override;
    void hearth_controller_v1_removed() override;

private:
    ShellProtocol &m_protocol;
    ShellController &m_controller;
    std::uint32_t m_id;
};

// The raw input of the controller tested, whose events go to the controller.
// The shell answers `ended` with testOver, which destroys the object.
class TestStream : public QtWayland::hearth_controller_input_v1
{
public:
    TestStream(ShellController &controller, ::hearth_controller_input_v1 *object)
        : QtWayland::hearth_controller_input_v1(object)
        , m_controller(controller)
    {
    }

    ~TestStream() override { destroy(); }

    TestStream(const TestStream &) = delete;
    TestStream &operator=(const TestStream &) = delete;

protected:
    void hearth_controller_input_v1_confirm_button(std::uint32_t place) override
    {
        m_controller.testConfirmsRight(place == Protocol::confirm_place_right);
    }

    void hearth_controller_input_v1_button(std::uint32_t button, std::uint32_t state,
                                           std::uint32_t) override
    {
        m_controller.testButton(static_cast<RawButton>(button), state == Protocol::state_pressed);
    }

    void hearth_controller_input_v1_axis(std::uint32_t axis, wl_fixed_t value,
                                         std::uint32_t) override
    {
        m_controller.testAxis(static_cast<RawAxis>(axis), wl_fixed_to_double(value));
    }

    void hearth_controller_input_v1_ended() override { m_controller.testEnded(); }

private:
    ShellController &m_controller;
};

// One hearth_display_v1. The controller hears of it once its events are in,
// as the output_configuration that follows them tells.
class DisplayProxy : public QtWayland::hearth_display_v1
{
public:
    DisplayProxy(ShellProtocol &protocol, ::hearth_display_v1 *object, std::uint32_t id)
        : QtWayland::hearth_display_v1(object)
        , m_protocol(protocol)
        , m_info{ .id = id }
    {
    }

    ~DisplayProxy() override { destroy(); }

    DisplayProxy(const DisplayProxy &) = delete;
    DisplayProxy &operator=(const DisplayProxy &) = delete;

    const DisplayInfo &info() const { return m_info; }

protected:
    void hearth_display_v1_connector(const QString &name, std::uint32_t built_in) override
    {
        m_info.connector = name;
        m_info.built_in = built_in != 0;
    }

    void hearth_display_v1_identity(const QString &make, const QString &model,
                                    const QString &serial) override
    {
        m_info.identified = true;
        m_info.make = make;
        m_info.model = model;
        m_info.serial = serial;
    }

    void hearth_display_v1_removed() override;

private:
    ShellProtocol &m_protocol;
    DisplayInfo m_info;
};

// A protocol array of 32-bit integers.
QByteArray words(const QList<std::uint32_t> &values)
{
    return QByteArray(reinterpret_cast<const char *>(values.constData()),
                      values.size() * qsizetype(sizeof(std::uint32_t)));
}

// The hearth_shell_v1 object. Its events go to the controller, except the
// output events, which are the host's.
class ShellProtocol : public QWaylandClientExtensionTemplate<ShellProtocol, &Protocol::destroy>,
                      public Protocol
{
public:
    ShellProtocol(ShellHost &host)
        : QWaylandClientExtensionTemplate(1)
        , m_host(host)
    {
    }

    // Binds the global from the registry Qt read when it connected, after
    // Qt bound every wl_output announced there. The shell decides from then
    // on which displays are enabled.
    bool bindGlobal()
    {
        initialize();
        if (!isActive()) {
            return false;
        }
        take_output_policy();
        return true;
    }

    void configureOutputs(std::uint32_t serial, const QList<std::uint32_t> &enabled,
                          std::uint32_t primary)
    {
        configure_outputs(serial, words(enabled), primary);
    }

    void setGameButtons(Controller::ButtonLabels labels, const QList<std::uint32_t> &buttons)
    {
        set_game_buttons(static_cast<std::uint32_t>(labels), words(buttons));
    }

    void setConfirmButton(Shell::ConfirmChoice choice)
    {
        set_confirm_button(static_cast<std::uint32_t>(choice));
    }

    void setPlayerOrder(const QList<std::uint32_t> &controllers)
    {
        set_player_order(words(controllers));
    }

    void startTest(std::uint32_t controller)
    {
        const auto found = m_controllers.find(controller);
        if (found != m_controllers.end()) {
            m_test = std::make_unique<TestStream>(m_host.m_controller, found->second->start_input());
        }
    }

    void stopTest() { m_test.reset(); }

    // The connector of a display, by which Qt names its screen; empty once it
    // is gone.
    QString connector(std::uint32_t display) const
    {
        const auto found = m_displays.find(display);
        return found == m_displays.end() ? QString() : found->second->info().connector;
    }

protected:
    void hearth_shell_v1_foreground(const QString &instance_id) override
    {
        m_host.m_controller.foreground(instance_id);
        m_host.described(!instance_id.isEmpty());
    }

    void hearth_shell_v1_primary_output(::wl_output *output) override
    {
        m_host.m_primaryOutput = outputName(output);
        m_host.showHome();
    }

    // Nothing waits for it yet: it is only logged.
    void hearth_shell_v1_output_level(::wl_output *output, wl_fixed_t level) override
    {
        qCInfo(lcHost) << "output" << outputName(output) << "is at level" << wl_fixed_to_double(level);
    }

    void hearth_shell_v1_retained_frame(::wl_output *output) override
    {
        m_host.m_retainedOutputs.append(outputName(output));
    }

    void hearth_shell_v1_controller(::hearth_controller_v1 *controller, std::uint32_t id) override
    {
        m_controllers.insert_or_assign(
            id, std::make_unique<ControllerProxy>(*this, m_host.m_controller, controller, id));
        m_host.m_controller.controllerConnected(id);
    }

    void hearth_shell_v1_controllers_interrupted() override
    {
        m_host.m_controller.controllersInterrupted();
    }

    void hearth_shell_v1_controllers_done() override
    {
        m_host.m_controller.controllersDone();
    }

    void hearth_shell_v1_keyboard(std::uint32_t id, const QString &syspath) override
    {
        m_host.m_controller.keyboardConnected(id, syspath);
    }

    void hearth_shell_v1_keyboard_removed(std::uint32_t id) override
    {
        m_host.m_controller.keyboardRemoved(id);
    }

    void hearth_shell_v1_primary_touch(std::uint32_t present) override
    {
        m_host.m_controller.primaryTouch(present != 0);
    }

    void hearth_shell_v1_display(::hearth_display_v1 *display, std::uint32_t id) override
    {
        m_newDisplays.append(id);
        m_displays.insert_or_assign(id, std::make_unique<DisplayProxy>(*this, display, id));
    }

    void hearth_shell_v1_output_configuration(std::uint32_t serial, wl_array *enabled,
                                              std::uint32_t primary) override
    {
        for (std::uint32_t id : std::exchange(m_newDisplays, {})) {
            m_host.m_controller.displayConnected(m_displays.at(id)->info());
        }
        const auto *data = static_cast<const std::uint32_t *>(enabled->data);
        const QList<std::uint32_t> ids(data, data + enabled->size / sizeof(std::uint32_t));
        m_host.m_controller.displaysConfigured(serial, ids, primary);
        QStringList secondary;
        for (std::uint32_t id : ids) {
            if (id != primary) {
                secondary.append(m_displays.at(id)->info().connector);
            }
        }
        m_host.setSecondaryOutputs(secondary);
    }

    void hearth_shell_v1_confirm_button(std::uint32_t place) override
    {
        m_host.m_controller.setConfirmsRight(place == confirm_place_right);
    }

    void hearth_shell_v1_button_labels(std::uint32_t labels) override
    {
        m_host.m_controller.setButtonLabels(static_cast<Controller::ButtonLabels>(labels));
    }

    void hearth_shell_v1_game_mapped(const QString &instance_id) override
    {
        m_host.m_controller.gameMapped(instance_id);
    }

    void hearth_shell_v1_game_gone(const QString &instance_id) override
    {
        m_host.m_controller.gameGone(instance_id);
    }

    void hearth_shell_v1_app_plays(std::uint32_t plays) override
    {
        m_host.m_controller.appPlays(plays != 0);
    }

    void hearth_shell_v1_action(std::uint32_t action, std::uint32_t state, std::uint32_t time,
                                ::hearth_controller_v1 *controller) override
    {
        const auto shellAction = static_cast<ShellAction>(action);
        const bool pressed = state == state_pressed;
        const auto source = std::find_if(
            m_controllers.cbegin(), m_controllers.cend(), [&](const auto &it) { return it.second->object() == controller; });
        if (source == m_controllers.cend()) {
            m_host.m_controller.action(shellAction, pressed, time);
        } else {
            m_host.m_controller.controllerAction(source->first, shellAction, pressed, time);
        }
    }

    void hearth_shell_v1_system_key(std::uint32_t key, std::uint32_t state, std::uint32_t time) override
    {
        m_host.m_controller.systemKey(static_cast<SystemKey>(key), state == state_pressed, time);
    }

private:
    friend class ControllerProxy;
    friend class DisplayProxy;

    // Called from the proxy's own event handler, which touches nothing of
    // the proxy after it returns.
    void controllerRemoved(std::uint32_t id)
    {
        m_host.m_controller.controllerRemoved(id);
        m_controllers.erase(id);
    }

    // As controllerRemoved. A display the controller has not heard of is
    // forgotten.
    void displayRemoved(std::uint32_t id)
    {
        if (m_newDisplays.removeAll(id) == 0) {
            m_host.m_controller.displayRemoved(id);
        }
        m_displays.erase(id);
    }

    static QString outputName(::wl_output *output)
    {
        auto *screen = QtWaylandClient::QWaylandScreen::fromWlOutput(output);
        return screen ? screen->name() : QString();
    }

    ShellHost &m_host;
    // Destroyed before the shell object, which the base class destroys.
    std::map<std::uint32_t, std::unique_ptr<ControllerProxy>> m_controllers;
    std::unique_ptr<TestStream> m_test;
    std::map<std::uint32_t, std::unique_ptr<DisplayProxy>> m_displays;
    // Those the controller has not heard of, in connection order.
    QList<std::uint32_t> m_newDisplays;
};

// Tells the controller whether the player gives any input, which the shell cannot
// see while a program has it.
class IdleProtocol
    : public QWaylandClientExtensionTemplate<IdleProtocol, &QtWayland::ext_idle_notifier_v1::destroy>,
      public QtWayland::ext_idle_notifier_v1
{
public:
    explicit IdleProtocol(ShellController &controller)
        : QWaylandClientExtensionTemplate(2)
        , m_controller(controller)
    {
    }

    bool bindGlobal()
    {
        initialize();
        const auto *application = qGuiApp->nativeInterface<QNativeInterface::QWaylandApplication>();
        ::wl_seat *seat = application ? application->seat() : nullptr;
        if (!isActive() || !seat) {
            return false;
        }
        m_input = std::make_unique<Notification>(m_controller, get_input_idle_notification(kDelayMs, seat));
        return true;
    }

private:
    // The timers of the shell count from then on.
    static constexpr std::uint32_t kDelayMs = 1000;

    class Notification : public QtWayland::ext_idle_notification_v1
    {
    public:
        Notification(ShellController &controller, ::ext_idle_notification_v1 *object)
            : QtWayland::ext_idle_notification_v1(object)
            , m_controller(controller)
        {
        }

        ~Notification() override { destroy(); }

        Notification(const Notification &) = delete;
        Notification &operator=(const Notification &) = delete;

    protected:
        void ext_idle_notification_v1_idled() override { m_controller.inputIdle(true); }
        void ext_idle_notification_v1_resumed() override { m_controller.inputIdle(false); }

    private:
        ShellController &m_controller;
    };

    ShellController &m_controller;
    // Destroyed before the notifier, which the base class destroys.
    std::unique_ptr<Notification> m_input;
};

void ControllerProxy::hearth_controller_v1_name(const QString &name)
{
    m_controller.controllerNamed(m_id, name);
}

void ControllerProxy::hearth_controller_v1_connection(std::uint32_t connection)
{
    m_controller.controllerConnection(m_id, static_cast<Shell::ControllerConnection>(connection));
}

void ControllerProxy::hearth_controller_v1_device(const QString &syspath)
{
    m_controller.controllerDevice(m_id, syspath);
}

void ControllerProxy::hearth_controller_v1_button_labels(std::uint32_t labels)
{
    m_controller.controllerLabels(m_id, static_cast<Controller::ButtonLabels>(labels));
}

void ControllerProxy::hearth_controller_v1_active()
{
    m_controller.controllerActive(m_id);
}

void ControllerProxy::hearth_controller_v1_player(std::uint32_t number)
{
    m_controller.controllerPlayer(m_id, number);
}

void ControllerProxy::hearth_controller_v1_removed()
{
    m_protocol.controllerRemoved(m_id);
}

void DisplayProxy::hearth_display_v1_removed()
{
    m_protocol.displayRemoved(m_info.id);
}

ShellHost::ShellHost(ShellController &controller, ::rust::Box<Covers> covers)
    : m_controller(controller)
    , m_home(m_engine)
    , m_menu(&m_engine, nullptr)
    , m_noController(&m_engine, nullptr)
    , m_notices(&m_engine, nullptr)
    , m_keyboard(&m_engine, nullptr)
{
    // The engine owns the provider.
    m_engine.addImageProvider(QStringLiteral("cover"), new CoverProvider(std::move(covers)));

    m_tick.setSingleShot(true);
    m_tick.setTimerType(Qt::PreciseTimer);
    connect(&m_tick, &QTimer::timeout, this, [this] { m_controller.tick(); });
    connect(&m_controller, &ShellController::tickScheduled, this,
            [this](qint32 delay) { m_tick.start(delay); });
    connect(&m_controller, &ShellController::tickCancelled, &m_tick, &QTimer::stop);

    // The shell runs on without a window, as when the display of a companion
    // goes before home shows.
    QGuiApplication::setQuitOnLastWindowClosed(false);

    // The compositor makes every window fullscreen, and moves one that names
    // no output with the primary output. Qt names one when it asks for
    // fullscreen itself, so the windows are shown as ordinary ones, without
    // the decorations Qt would draw.
    for (QQuickView *layer : { &m_menu, &m_noController, &m_notices, &m_keyboard }) {
        QSurfaceFormat format = layer->format();
        format.setAlphaBufferSize(8);
        layer->setFormat(format);
        layer->setFlag(Qt::FramelessWindowHint);
        layer->setColor(Qt::transparent);
    }
}

ShellHost::~ShellHost() = default;

void ShellHost::startWatchdog(std::int32_t intervalMs)
{
    connect(&m_watchdog, &QTimer::timeout, this, [] { notifyWatchdog(); });
    m_watchdog.start(intervalMs);
}

bool ShellHost::bind()
{
    if (QGuiApplication::platformName() != QStringLiteral("wayland")) {
        qCCritical(lcHost) << "the shell runs on Wayland only, not on" << QGuiApplication::platformName();
        return false;
    }
    m_protocol = std::make_unique<ShellProtocol>(*this);
    m_idle = std::make_unique<IdleProtocol>(m_controller);
    m_programKeyboard = std::make_unique<ProgramKeyboard>(m_controller);
    if (!m_protocol->bindGlobal() || !m_idle->bindGlobal() || !m_programKeyboard->bind()) {
        return false;
    }
    // The controller emits its signals from inside ShellController::handle,
    // while the Rust side holds the controller mutably. Property
    // notifications are direct: their receivers, the views' bindings, only
    // read the properties the controller published before notifying.
    // Display effects are queued, so the protocol requests and window
    // changes run after handle has returned, in the order it emitted them:
    // showing a window can dispatch Wayland events, whose handlers feed the
    // controller, and must not re-enter it.
    connect(&m_controller, &ShellController::homeRequested, this,
            [this] { m_protocol->show_home(); }, Qt::QueuedConnection);
    connect(&m_controller, &ShellController::gameRequested, this,
            [this](const QString &instance) { m_protocol->show_game(instance); },
            Qt::QueuedConnection);
    connect(&m_controller, &ShellController::menuRequested, this, &ShellHost::showMenu,
            Qt::QueuedConnection);
    connect(&m_controller, &ShellController::noControllerRequested, this,
            &ShellHost::showNoController, Qt::QueuedConnection);
    connect(&m_controller, &ShellController::noticesRequested, this, &ShellHost::showNotices,
            Qt::QueuedConnection);
    connect(&m_controller, &ShellController::keyboardRequested, this, &ShellHost::showKeyboard,
            Qt::QueuedConnection);
    connect(&m_controller, &ShellController::typed, this,
            [this](const QString &character, std::uint32_t code, bool shift) {
                m_typed.append({ character, code, shift });
                sendTyped();
            },
            Qt::QueuedConnection);
    connect(&m_controller, &ShellController::displaysRequested, this,
            [this](std::uint32_t serial, const QList<std::uint32_t> &enabled, std::uint32_t primary) {
                m_protocol->configureOutputs(serial, enabled, primary);
            },
            Qt::QueuedConnection);
    connect(&m_controller, &ShellController::libraryOpened, this, &ShellHost::open,
            Qt::QueuedConnection);
    connect(&m_controller, &ShellController::startFailed, this, &ShellHost::fail);
    connect(&m_controller, &ShellController::gameButtonsRequested, this,
            [this](Controller::ButtonLabels labels, const QList<std::uint32_t> &buttons) {
                m_protocol->setGameButtons(labels, buttons);
            },
            Qt::QueuedConnection);
    m_protocol->set_vibration(m_controller.vibration());
    connect(&m_controller, &ShellController::vibrationChanged, this,
            [this] { m_protocol->set_vibration(m_controller.vibration()); }, Qt::QueuedConnection);
    connect(&m_controller, &ShellController::vibrationStopRequested, this,
            [this] { m_protocol->stop_vibration(); }, Qt::QueuedConnection);
    connect(&m_controller, &ShellController::playerOrderRequested, this,
            [this](const QList<std::uint32_t> &controllers) { m_protocol->setPlayerOrder(controllers); },
            Qt::QueuedConnection);
    connect(&m_controller, &ShellController::testRequested, this,
            [this](std::uint32_t controller) { m_protocol->startTest(controller); },
            Qt::QueuedConnection);
    connect(&m_controller, &ShellController::testOver, this, [this] { m_protocol->stopTest(); },
            Qt::QueuedConnection);
    connect(&m_controller, &ShellController::confirmChoiceChanged, this,
            [this] { m_protocol->setConfirmButton(m_controller.confirmChoice()); },
            Qt::QueuedConnection);
    m_protocol->setConfirmButton(m_controller.confirmChoice());
    connect(&m_controller, &ShellController::languageChanged, this, &ShellHost::applyLanguage,
            Qt::QueuedConnection);
    connect(&m_controller, &ShellController::lightRequested, this, &ShellHost::lightDisplay,
            Qt::QueuedConnection);
    connect(qGuiApp, &QGuiApplication::screenAdded, this, &ShellHost::lightScreens);
    return true;
}

void ShellHost::fail()
{
    std::_Exit(EXIT_FAILURE);
}

bool ShellHost::load()
{
    QCoreApplication::installTranslator(&m_translator);
    applyLanguage();
    if (!prepareHome(m_home, true)) {
        return false;
    }
    connect(&m_home, &HomeWindow::prepared, this, &ShellHost::homePrepared);
    connect(&m_home, &HomeWindow::revealed, this, [this] { m_controller.started(); },
            Qt::SingleShotConnection);
    connect(&m_home, &HomeWindow::covered, this, [this] { m_controller.sceneShown(); });
    // A screen appears once its output is enabled, and goes with it, its
    // companion before Qt would move it to another screen.
    connect(qGuiApp, &QGuiApplication::screenAdded, this, &ShellHost::placeCompanions,
            Qt::QueuedConnection);
    connect(qGuiApp, &QGuiApplication::screenRemoved, this,
            [this](QScreen *screen) { m_companions.erase(screen); });
    m_loaded = true;
    showHome();
    placeCompanions();
    return true;
}

void ShellHost::open()
{
    m_open = true;
    m_home.open();
    for (const auto &[screen, companion] : m_companions) {
        companion->open();
    }
    if (!prepare(m_menu, "QuickAccess", Protocol::role_overlay)
        || !prepare(m_noController, "NoController", Protocol::role_overlay)
        || !prepare(m_notices, "NoticeLayer", Protocol::role_notice)
        || !prepare(m_keyboard, "ProgramKeyboard", Protocol::role_keyboard)) {
        fail();
        return;
    }
    // The menu window leaves once its panel has slid out, the no-controller
    // window once its card has faded out, and the notice window once its last
    // notice or the level indicator has.
    connect(m_menu.rootObject(), SIGNAL(dismissed()), this, SLOT(hideMenu()));
    connect(m_noController.rootObject(), SIGNAL(dismissed()), this, SLOT(hideNoController()));
    connect(m_notices.rootObject(), SIGNAL(cleared()), this, SLOT(hideNotices()));
    connect(m_keyboard.rootObject(), SIGNAL(dismissed()), this, SLOT(hideKeyboard()));
    connect(m_keyboard.rootObject(), SIGNAL(keysChanged()), this, SLOT(maskKeyboard()));
    maskKeyboard();
}

void ShellHost::homePrepared()
{
    m_firstScreenReady = true;
    m_controller.screenReady();
    showHome();
    placeCompanions();
}

void ShellHost::described(bool gameInFront)
{
    if (!std::exchange(m_described, true)) {
        m_gameInFront = gameInFront;
        showHome();
        QMetaObject::invokeMethod(this, &ShellHost::placeCompanions, Qt::QueuedConnection);
    }
}

bool ShellHost::prepareHome(HomeWindow &window, bool primary)
{
    if (!prepare(window, "ShellWindow", Protocol::role_home,
                 { { QStringLiteral("primary"), primary } })) {
        return false;
    }
    window.follow();
    if (m_open) {
        window.open();
    }
    return true;
}

bool ShellHost::prepare(QQuickView &view, const char *component, std::uint32_t role,
                        QVariantMap properties)
{
    view.setResizeMode(QQuickView::SizeRootObjectToView);
    properties.insert(QStringLiteral("shell"), QVariant::fromValue(&m_controller));
    view.setInitialProperties(properties);
    view.loadFromModule("Hearth.Shell", component);
    if (view.status() != QQuickView::Ready) {
        for (const QQmlError &error : view.errors()) {
            qCCritical(lcHost) << error;
        }
        return false;
    }
    view.installEventFilter(this);

    // The role must reach the compositor before the surface's first buffer.
    // Qt creates the first wl_surface in the platform window's constructor,
    // before a handler can be connected, so that surface gets its role here;
    // Qt creates a new one each time the window is shown again after being
    // hidden, and emits wlSurfaceCreated before that surface gets its
    // xdg_toplevel or any buffer.
    view.create();
    auto *window = dynamic_cast<QtWaylandClient::QWaylandWindow *>(view.handle());
    if (!window || !window->wlSurface()) {
        qCCritical(lcHost) << "no Wayland surface for" << component;
        return false;
    }
    const auto setRole = [this, window, role, root = view.rootObject()] {
        m_protocol->set_role(window->wlSurface(), role);
        if (role == Protocol::role_overlay) {
            m_protocol->set_overlay_dim(window->wlSurface(),
                                        wl_fixed_from_double(root->property("dim").toDouble()));
        }
    };
    setRole();
    connect(window, &QtWaylandClient::QWaylandWindow::wlSurfaceCreated, this, setRole,
            Qt::DirectConnection);
    return true;
}

bool ShellHost::isDue(const HomeWindow &window, const QString &output) const
{
    return m_firstScreenReady ? window.isPrepared()
                              : !m_gameInFront && !m_retainedOutputs.contains(output);
}

// Every string on screen changes at once: the clock's, then those of the
// views, which are evaluated again.
void ShellHost::applyLanguage()
{
    const QString locale = m_controller.locale();
    QLocale::setDefault(QLocale(locale));
    const auto translation = m_controller.translation();
    if (!m_translator.load(translation.data(), static_cast<int>(translation.size()))) {
        qCCritical(lcHost) << "the translation for" << locale << "cannot be read";
    }
    if (auto *clock = m_engine.singletonInstance<WallClock *>("Hearth.Shell", "WallClock")) {
        clock->followLocale();
    } else {
        qCCritical(lcHost) << "the wall clock is not available";
    }
    m_engine.retranslate();
}

void ShellHost::showHome()
{
    if (m_loaded && m_described && !m_primaryOutput.isEmpty() && isDue(m_home, m_primaryOutput)) {
        m_home.show();
    }
}

// Queued: showing a window can dispatch Wayland events.
void ShellHost::setSecondaryOutputs(const QStringList &connectors)
{
    m_secondaryOutputs = connectors;
    QMetaObject::invokeMethod(this, &ShellHost::placeCompanions, Qt::QueuedConnection);
}

void ShellHost::placeCompanions()
{
    if (!m_loaded || !m_described) {
        return;
    }
    for (auto companion = m_companions.begin(); companion != m_companions.end();) {
        companion = m_secondaryOutputs.contains(companion->first->name())
            ? std::next(companion)
            : m_companions.erase(companion);
    }
    // Showing a window can dispatch the removal of any screen.
    const QList<QScreen *> connected = QGuiApplication::screens();
    const QList<QPointer<QScreen>> screens(connected.begin(), connected.end());
    for (const QPointer<QScreen> &screen : screens) {
        if (!screen || !m_secondaryOutputs.contains(screen->name())) {
            continue;
        }
        // Out of the map while it is shown, so that it outlives its screen.
        std::unique_ptr<HomeWindow> companion;
        if (auto placed = m_companions.extract(screen.data())) {
            companion = std::move(placed.mapped());
        } else {
            companion = std::make_unique<HomeWindow>(m_engine);
            companion->setScreen(screen);
            if (!prepareHome(*companion, false)) {
                continue;
            }
            connect(companion.get(), &HomeWindow::prepared, this, &ShellHost::placeCompanions,
                    Qt::QueuedConnection);
        }
        if (!companion->isVisible() && isDue(*companion, screen->name())) {
            // Fullscreen names the output, which the companion stays on.
            companion->showFullScreen();
        }
        if (screen) {
            m_companions.emplace(screen, std::move(companion));
        }
    }
}

void ShellHost::lightDisplay(std::uint32_t display, Shell::DisplayLight light, bool undimmed)
{
    const QString connector = m_protocol->connector(display);
    if (!connector.isEmpty()) {
        m_lights.insert_or_assign(connector, Light{ light, undimmed });
        lightScreens();
    }
}

void ShellHost::lightScreens()
{
    const QObject *tokens = m_engine.singletonInstance<QObject *>("Hearth.Design", "Tokens");
    for (const QScreen *screen : QGuiApplication::screens()) {
        const auto found = m_lights.find(screen->name());
        if (found == m_lights.end()) {
            continue;
        }
        const auto [light, undimmed] = found->second;
        m_lights.erase(found);
        const double level = light == Shell::DisplayLight::Lit ? 1
            : light == Shell::DisplayLight::Off                ? 0
                                                               : tokens->property("idleDimLevel").toDouble();
        const int duration = tokens->property(undimmed ? "durationFast" : "durationSlow").toInt();
        const auto *output = static_cast<const QtWaylandClient::QWaylandScreen *>(screen->handle());
        m_protocol->set_output_level(output->output(), wl_fixed_from_double(level), duration);
    }
}

void ShellHost::showMenu(bool mapped)
{
    m_menuMapped = mapped;
    // The compositor puts the overlay shown last on top: the menu waits for the
    // no-controller state to go.
    if (mapped && !m_noControllerMapped) {
        m_menu.show();
    }
    m_menu.rootObject()->setProperty("mapped", mapped);
}

void ShellHost::hideMenu()
{
    if (!m_menuMapped) {
        m_menu.hide();
        sendTyped();
    }
}

void ShellHost::showNoController(bool mapped)
{
    m_noControllerMapped = mapped;
    if (mapped) {
        m_noController.show();
    } else if (m_menuMapped) {
        m_menu.show();
    }
    m_noController.rootObject()->setProperty("mapped", mapped);
}

void ShellHost::hideNoController()
{
    if (!m_noControllerMapped) {
        m_noController.hide();
        sendTyped();
    }
}

void ShellHost::showNotices(bool mapped)
{
    m_noticesMapped = mapped;
    if (mapped) {
        m_notices.show();
    }
}

void ShellHost::hideNotices()
{
    if (!m_noticesMapped) {
        m_notices.hide();
    }
}

void ShellHost::showKeyboard(bool mapped)
{
    m_keyboardMapped = mapped;
    if (mapped) {
        m_typed.clear();
        m_programKeyboard->prepare();
        m_keyboard.show();
    }
    m_keyboard.rootObject()->setProperty("mapped", mapped);
}

void ShellHost::sendTyped()
{
    if (m_menu.isVisible() || m_noController.isVisible()) {
        return;
    }
    for (const Typed &typed : std::exchange(m_typed, {})) {
        m_programKeyboard->type(typed.character, typed.code, typed.shift);
    }
}

void ShellHost::hideKeyboard()
{
    if (!m_keyboardMapped) {
        m_keyboard.hide();
    }
}

void ShellHost::maskKeyboard()
{
    m_keyboard.setMask(m_keyboard.rootObject()->property("keys").toRectF().toAlignedRect());
}

bool ShellHost::eventFilter(QObject *watched, QEvent *event)
{
    if (event->type() != QEvent::KeyPress && event->type() != QEvent::KeyRelease) {
        return QObject::eventFilter(watched, event);
    }
    // The state machine repeats held directions and editing keys itself.
    const auto *key = static_cast<QKeyEvent *>(event);
    if (!key->isAutoRepeat()) {
        m_controller.key(static_cast<Qt::Key>(key->key()), key->text(),
                         event->type() == QEvent::KeyPress,
                         static_cast<std::uint32_t>(key->timestamp()));
    }
    return true;
}

std::unique_ptr<ShellHost> newShellHost(ShellController &controller, ::rust::Box<Covers> covers)
{
    return std::make_unique<ShellHost>(controller, std::move(covers));
}

std::unique_ptr<ShellController> newShellController(ShellSetup setup)
{
    return std::make_unique<ShellController>(std::move(setup));
}

} // namespace hearth

#include "hearth-shell-client/window_host.h"

#include "hearth-shell-client/src/host.cxx.h"

#include <QtCore/QLocale>
#include <QtCore/QLoggingCategory>
#include <QtCore/QPointer>
#include <QtGui/QGuiApplication>
#include <QtGui/QKeyEvent>
#include <QtGui/QScreen>
#include <QtQml/QQmlError>
#include <QtWaylandClient/QWaylandClientExtensionTemplate>
#include <QtWaylandClient/private/qwaylandscreen_p.h>
#include <QtWaylandClient/private/qwaylandwindow_p.h>

#include <algorithm>
#include <cstdlib>
#include <map>
#include <optional>

#include "qwayland-hearth-shell-v1.h"

namespace hearth {

namespace {

Q_LOGGING_CATEGORY(lcHost, "hearth.client")

using Protocol = QtWayland::hearth_shell_v1;
using InputProtocol = QtWayland::hearth_controller_input_v1;

static_assert(static_cast<std::uint32_t>(Controller::ButtonLabels::Position) == Protocol::button_labels_position);
static_assert(static_cast<std::uint32_t>(Controller::ButtonLabels::Xbox) == Protocol::button_labels_xbox);
static_assert(static_cast<std::uint32_t>(Controller::ButtonLabels::PlayStation) == Protocol::button_labels_playstation);
static_assert(static_cast<std::uint32_t>(Controller::ButtonLabels::Nintendo) == Protocol::button_labels_nintendo);

static_assert(static_cast<std::uint32_t>(Axis::LeftX) == InputProtocol::axis_left_x);
static_assert(static_cast<std::uint32_t>(Axis::LeftY) == InputProtocol::axis_left_y);
static_assert(static_cast<std::uint32_t>(Axis::RightX) == InputProtocol::axis_right_x);
static_assert(static_cast<std::uint32_t>(Axis::RightY) == InputProtocol::axis_right_y);
static_assert(static_cast<std::uint32_t>(Axis::L2) == InputProtocol::axis_l2);
static_assert(static_cast<std::uint32_t>(Axis::R2) == InputProtocol::axis_r2);

// The button of an action of the compositor; none for one that means nothing
// here.
std::optional<Button> buttonOf(std::uint32_t action)
{
    switch (action) {
    case Protocol::action_accept:
        return Button::Accept;
    case Protocol::action_back:
        return Button::Back;
    case Protocol::action_up:
        return Button::Up;
    case Protocol::action_down:
        return Button::Down;
    case Protocol::action_left:
        return Button::Left;
    case Protocol::action_right:
        return Button::Right;
    case Protocol::action_guide:
        return Button::Home;
    case Protocol::action_quick:
        return Button::Quick;
    default:
        return std::nullopt;
    }
}

// As buttonOf, for a key of a keyboard.
std::optional<Button> buttonOfKey(int key)
{
    switch (key) {
    case Qt::Key_Return:
    case Qt::Key_Enter:
        return Button::Accept;
    case Qt::Key_Escape:
    case Qt::Key_Backspace:
        return Button::Back;
    case Qt::Key_Up:
        return Button::Up;
    case Qt::Key_Down:
        return Button::Down;
    case Qt::Key_Left:
        return Button::Left;
    case Qt::Key_Right:
        return Button::Right;
    default:
        return std::nullopt;
    }
}

// The place of a button of the raw input.
std::optional<Controller::ControllerButton> placeOf(std::uint32_t button)
{
    using Place = Controller::ControllerButton;
    switch (button) {
    case InputProtocol::button_south:
        return Place::BottomButton;
    case InputProtocol::button_east:
        return Place::RightButton;
    case InputProtocol::button_north:
        return Place::TopButton;
    case InputProtocol::button_west:
        return Place::LeftButton;
    case InputProtocol::button_l1:
        return Place::L1Button;
    case InputProtocol::button_r1:
        return Place::R1Button;
    case InputProtocol::button_l3:
        return Place::L3Button;
    case InputProtocol::button_r3:
        return Place::R3Button;
    case InputProtocol::button_select:
        return Place::SelectButton;
    case InputProtocol::button_start:
        return Place::StartButton;
    case InputProtocol::button_dpad_up:
        return Place::DpadUpButton;
    case InputProtocol::button_dpad_down:
        return Place::DpadDownButton;
    case InputProtocol::button_dpad_left:
        return Place::DpadLeftButton;
    case InputProtocol::button_dpad_right:
        return Place::DpadRightButton;
    default:
        return std::nullopt;
    }
}

} // namespace

// One hearth_controller_v1, destroyed once removed, as the protocol asks.
class ControllerProxy : public QtWayland::hearth_controller_v1
{
public:
    ControllerProxy(ShellProtocol &protocol, ::hearth_controller_v1 *object, std::uint32_t id)
        : QtWayland::hearth_controller_v1(object)
        , m_protocol(protocol)
        , m_id(id)
    {
    }

    ~ControllerProxy() override { destroy(); }

    ControllerProxy(const ControllerProxy &) = delete;
    ControllerProxy &operator=(const ControllerProxy &) = delete;

    const QString &name() const { return m_name; }
    bool vibrates() const { return m_vibrates; }

protected:
    void hearth_controller_v1_vibration(std::uint32_t available) override { m_vibrates = available != 0; }
    void hearth_controller_v1_name(const QString &name) override { m_name = name; }
    void hearth_controller_v1_removed() override;

private:
    ShellProtocol &m_protocol;
    std::uint32_t m_id;
    QString m_name;
    bool m_vibrates = false;
};

// The raw input of one controller, whose events go to the client.
class InputStream : public QtWayland::hearth_controller_input_v1
{
public:
    InputStream(ShellClient &client, ::hearth_controller_input_v1 *object)
        : QtWayland::hearth_controller_input_v1(object)
        , m_client(client)
    {
    }

    ~InputStream() override { destroy(); }

    InputStream(const InputStream &) = delete;
    InputStream &operator=(const InputStream &) = delete;

    bool ended() const { return m_ended; }

protected:
    void hearth_controller_input_v1_button(std::uint32_t button, std::uint32_t state,
                                           std::uint32_t) override
    {
        const auto place = placeOf(button);
        if (place && state == Protocol::state_pressed) {
            m_client.rawPress(*place);
        }
    }

    void hearth_controller_input_v1_axis(std::uint32_t axis, wl_fixed_t value,
                                         std::uint32_t) override
    {
        m_client.rawAxis(static_cast<Axis>(axis), wl_fixed_to_double(value));
    }

    void hearth_controller_input_v1_ended() override
    {
        qCInfo(lcHost) << "the raw input ended";
        m_ended = true;
    }

private:
    ShellClient &m_client;
    bool m_ended = false;
};

// The hearth_shell_v1 object, without the output policy: the compositor
// chooses the enabled displays by itself.
class ShellProtocol
    : public QWaylandClientExtensionTemplate<ShellProtocol, &Protocol::destroy>,
      public Protocol
{
public:
    explicit ShellProtocol(WindowHost &host)
        : QWaylandClientExtensionTemplate(1)
        , m_host(host)
    {
    }

    // Binds the global from the registry Qt read when it connected, after Qt
    // bound every wl_output announced there.
    bool bindGlobal()
    {
        initialize();
        return isActive();
    }

    // Starts the raw input of a controller, unless it is under way.
    void startInput(std::uint32_t id)
    {
        if (m_input && !m_input->ended() && m_raw == id) {
            return;
        }
        m_input.reset();
        const auto controller = m_controllers.find(id);
        if (controller != m_controllers.end()) {
            m_input = std::make_unique<InputStream>(m_host.m_client, controller->second->start_input());
            m_raw = id;
            m_host.m_client.inputStarted();
        }
    }

    void stopInput() { m_input.reset(); }

    void vibrate(std::uint32_t id)
    {
        const auto controller = m_controllers.find(id);
        if (controller != m_controllers.end()) {
            controller->second->vibrate();
        }
    }

protected:
    void hearth_shell_v1_foreground(const QString &instance_id) override
    {
        m_host.m_client.foreground(!instance_id.isEmpty());
    }

    void hearth_shell_v1_primary_output(::wl_output *output) override
    {
        auto *screen = QtWaylandClient::QWaylandScreen::fromWlOutput(output);
        m_host.m_primaryOutput = screen ? screen->name() : QString();
        QMetaObject::invokeMethod(&m_host, &WindowHost::place, Qt::QueuedConnection);
    }

    void hearth_shell_v1_confirm_button(std::uint32_t place) override
    {
        m_confirmsRight = place == confirm_place_right;
        m_host.m_client.hints(m_labels, m_confirmsRight);
    }

    void hearth_shell_v1_button_labels(std::uint32_t labels) override
    {
        // Those of a later protocol are unknown here.
        m_labels = labels <= button_labels_nintendo ? static_cast<Controller::ButtonLabels>(labels)
                                                    : Controller::ButtonLabels::Position;
        m_host.m_client.hints(m_labels, m_confirmsRight);
    }

    void hearth_shell_v1_action(std::uint32_t action, std::uint32_t state, std::uint32_t,
                                ::hearth_controller_v1 *from) override
    {
        const auto button = buttonOf(action);
        if (button && state == state_pressed) {
            const auto controller = std::find_if(m_controllers.begin(), m_controllers.end(), [from](const auto &entry) {
                return entry.second->object() == from;
            });
            m_host.m_client.press(*button, controller == m_controllers.end() ? -1 : std::int64_t(controller->first));
        }
    }

    void hearth_shell_v1_controller(::hearth_controller_v1 *controller, std::uint32_t id) override
    {
        m_controllers.insert_or_assign(id, std::make_unique<ControllerProxy>(*this, controller, id));
    }

    void hearth_shell_v1_controllers_done() override
    {
        QList<std::uint32_t> ids;
        QList<std::uint32_t> vibrating;
        QStringList names;
        for (const auto &[id, controller] : m_controllers) {
            ids.append(id);
            names.append(controller->name());
            if (controller->vibrates()) {
                vibrating.append(id);
            }
        }
        m_host.m_client.controllers(ids, names, vibrating);
    }

    // Nothing here depends on which displays there are.
    void hearth_shell_v1_display(::hearth_display_v1 *display, std::uint32_t) override
    {
        hearth_display_v1_destroy(display);
    }

private:
    friend class ControllerProxy;

    WindowHost &m_host;
    Controller::ButtonLabels m_labels = Controller::ButtonLabels::Position;
    bool m_confirmsRight = false;
    // Destroyed before the shell object, which the base class destroys.
    std::map<std::uint32_t, std::unique_ptr<ControllerProxy>> m_controllers;
    std::unique_ptr<InputStream> m_input;
    // The id of the controller of m_input.
    std::uint32_t m_raw = 0;
};

// Destroys this object, last.
void ControllerProxy::hearth_controller_v1_removed()
{
    m_protocol.m_controllers.erase(m_id);
}

WindowHost::WindowHost(ShellClient &client)
    : m_client(client)
    , m_primary(&m_engine, nullptr)
{
    // The client runs on without a window, as while a game is played.
    QGuiApplication::setQuitOnLastWindowClosed(false);
}

WindowHost::~WindowHost() = default;

bool WindowHost::bind()
{
    if (QGuiApplication::platformName() != QStringLiteral("wayland")) {
        qCCritical(lcHost) << "the client runs on Wayland only, not on" << QGuiApplication::platformName();
        return false;
    }
    m_protocol = std::make_unique<ShellProtocol>(*this);
    return m_protocol->bindGlobal();
}

bool WindowHost::load(::rust::Str module, ::rust::Str window, ::rust::Str locale,
                      ::rust::Slice<const std::uint8_t> translation)
{
    m_module = QString::fromUtf8(module.data(), qsizetype(module.size()));
    m_window = QString::fromUtf8(window.data(), qsizetype(window.size()));
    QLocale::setDefault(QLocale(QString::fromUtf8(locale.data(), qsizetype(locale.size()))));
    if (!m_translator.load(translation.data(), static_cast<int>(translation.size()))) {
        qCCritical(lcHost) << "the translation cannot be read";
    }
    QCoreApplication::installTranslator(&m_translator);
    // Queued: showing a window can dispatch Wayland events, whose handlers
    // feed the controller, and must not re-enter it.
    connect(
            &m_client, &ShellClient::showRequested, this,
            [this] {
                m_showing = true;
                place();
            },
            Qt::QueuedConnection);
    connect(&m_client, &ShellClient::inputRequested, this,
            [this](std::uint32_t controller) { m_protocol->startInput(controller); }, Qt::QueuedConnection);
    connect(&m_client, &ShellClient::inputNotNeeded, this, [this] { m_protocol->stopInput(); },
            Qt::QueuedConnection);
    connect(&m_client, &ShellClient::vibrationRequested, this,
            [this](std::uint32_t controller) { m_protocol->vibrate(controller); }, Qt::QueuedConnection);
    // At once: the compositor keeps the last picture until the shell's only if
    // the client goes with its windows (ADR 0017), which Qt closes as it quits.
    connect(&m_client, &ShellClient::leaveRequested, this, [] { std::_Exit(EXIT_SUCCESS); },
            Qt::QueuedConnection);
    connect(qGuiApp, &QGuiApplication::screenAdded, this, &WindowHost::place, Qt::QueuedConnection);
    // Before Qt would move the window to another screen.
    connect(qGuiApp, &QGuiApplication::screenRemoved, this,
            [this](QScreen *screen) { m_others.erase(screen); });
    return prepare(m_primary, true);
}

void WindowHost::startWatchdog(std::int32_t intervalMs)
{
    connect(&m_watchdog, &QTimer::timeout, this, [] { notifyWatchdog(); });
    m_watchdog.start(intervalMs);
}

bool WindowHost::prepare(QQuickView &window, bool primary)
{
    // The compositor makes every window fullscreen, and moves one that names
    // no output with the primary output: the one there is shown as an ordinary
    // window, without the decorations that Qt would draw.
    window.setFlag(Qt::FramelessWindowHint);
    window.setResizeMode(QQuickView::SizeRootObjectToView);
    window.setInitialProperties({ { QStringLiteral("controller"), QVariant::fromValue(&m_client) },
                                  { QStringLiteral("primary"), primary } });
    window.loadFromModule(m_module, m_window);
    if (window.status() != QQuickView::Ready) {
        for (const QQmlError &error : window.errors()) {
            qCCritical(lcHost) << error;
        }
        return false;
    }
    window.installEventFilter(this);

    // The role must reach the compositor before the first buffer of the
    // surface, which Qt creates with the platform window. A window is shown
    // once and never hidden, so it keeps that surface.
    window.create();
    auto *platform = dynamic_cast<QtWaylandClient::QWaylandWindow *>(window.handle());
    if (!platform || !platform->wlSurface()) {
        qCCritical(lcHost) << "no Wayland surface";
        return false;
    }
    m_protocol->set_role(platform->wlSurface(), Protocol::role_home);
    return true;
}

void WindowHost::place()
{
    if (!m_showing || m_primaryOutput.isEmpty()) {
        return;
    }
    // Showing a window can dispatch the removal of any screen.
    const QList<QScreen *> connected = QGuiApplication::screens();
    const QList<QPointer<QScreen>> screens(connected.begin(), connected.end());
    for (const QPointer<QScreen> &screen : screens) {
        if (!screen) {
            continue;
        }
        if (screen->name() == m_primaryOutput) {
            m_others.erase(screen);
        } else if (m_others.count(screen) == 0) {
            auto window = std::make_unique<QQuickView>(&m_engine, nullptr);
            window->setScreen(screen);
            if (prepare(*window, false)) {
                // Fullscreen names the output, which the window stays on. Out of
                // the map while it is shown, so that it outlives its screen.
                window->showFullScreen();
                if (screen) {
                    m_others.emplace(screen, std::move(window));
                }
            }
        }
    }
    if (!m_primary.isVisible()) {
        connect(&m_primary, &QQuickWindow::frameSwapped, &m_client, &ShellClient::drawn,
                static_cast<Qt::ConnectionType>(Qt::QueuedConnection | Qt::SingleShotConnection));
        m_primary.show();
        m_protocol->show_home();
    }
}

bool WindowHost::eventFilter(QObject *watched, QEvent *event)
{
    if (event->type() != QEvent::KeyPress) {
        return QObject::eventFilter(watched, event);
    }
    const auto *key = static_cast<QKeyEvent *>(event);
    const auto button = buttonOfKey(key->key());
    if (button && !key->isAutoRepeat()) {
        m_client.press(*button, -1);
    }
    return true;
}

std::unique_ptr<WindowHost> newWindowHost(ShellClient &client)
{
    return std::make_unique<WindowHost>(client);
}

} // namespace hearth

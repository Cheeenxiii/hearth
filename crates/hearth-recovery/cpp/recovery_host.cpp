#include "hearth-recovery/recovery_host.h"

#include "hearth-recovery/src/bridge/controller.cxxqt.h"
#include "hearth-recovery/src/bridge/host.cxx.h"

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

#include <memory>
#include <optional>
#include <vector>

#include "qwayland-hearth-shell-v1.h"

namespace hearth {

namespace {

Q_LOGGING_CATEGORY(lcHost, "hearth.recovery")

using Protocol = QtWayland::hearth_shell_v1;

static_assert(static_cast<std::uint32_t>(Controller::ButtonLabels::Position) == Protocol::button_labels_position);
static_assert(static_cast<std::uint32_t>(Controller::ButtonLabels::Xbox) == Protocol::button_labels_xbox);
static_assert(static_cast<std::uint32_t>(Controller::ButtonLabels::PlayStation) == Protocol::button_labels_playstation);
static_assert(static_cast<std::uint32_t>(Controller::ButtonLabels::Nintendo) == Protocol::button_labels_nintendo);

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
    case Protocol::action_quick:
        return Button::Home;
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

} // namespace

// A display, of which only a panel of the machine matters: its size gives the scale.
// It is kept once removed, since a panel that comes back has the same name.
class DisplayProxy : public QtWayland::hearth_display_v1
{
public:
    DisplayProxy(RecoveryController &controller, ::hearth_display_v1 *object)
        : QtWayland::hearth_display_v1(object)
        , m_controller(controller)
    {
    }

    ~DisplayProxy() override { destroy(); }

    DisplayProxy(const DisplayProxy &) = delete;
    DisplayProxy &operator=(const DisplayProxy &) = delete;

protected:
    void hearth_display_v1_connector(const QString &name, std::uint32_t built_in) override
    {
        QStringList panels = m_controller.getBuiltInPanels();
        if (built_in != 0 && !panels.contains(name)) {
            panels.append(name);
            m_controller.setBuiltInPanels(panels);
        }
    }

private:
    RecoveryController &m_controller;
};

// The hearth_shell_v1 object, without the output policy: the compositor
// chooses the enabled displays by itself.
class RecoveryProtocol
    : public QWaylandClientExtensionTemplate<RecoveryProtocol, &Protocol::destroy>,
      public Protocol
{
public:
    explicit RecoveryProtocol(RecoveryHost &host)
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

protected:
    void hearth_shell_v1_foreground(const QString &instance_id) override
    {
        m_host.m_controller.foreground(!instance_id.isEmpty());
    }

    void hearth_shell_v1_primary_output(::wl_output *output) override
    {
        auto *screen = QtWaylandClient::QWaylandScreen::fromWlOutput(output);
        m_host.m_primaryOutput = screen ? screen->name() : QString();
        QMetaObject::invokeMethod(&m_host, &RecoveryHost::place, Qt::QueuedConnection);
    }

    void hearth_shell_v1_confirm_button(std::uint32_t place) override
    {
        m_host.m_controller.setConfirmsRight(place == confirm_place_right);
    }

    void hearth_shell_v1_button_labels(std::uint32_t labels) override
    {
        // Those of a later protocol are unknown here.
        m_host.m_controller.setButtonLabels(labels <= button_labels_nintendo
                                                ? static_cast<Controller::ButtonLabels>(labels)
                                                : Controller::ButtonLabels::Position);
    }

    void hearth_shell_v1_action(std::uint32_t action, std::uint32_t state, std::uint32_t,
                                ::hearth_controller_v1 *) override
    {
        const auto button = buttonOf(action);
        if (button && state == state_pressed) {
            m_host.m_controller.press(*button);
        }
    }

    // Nothing here depends on which controllers there are.
    void hearth_shell_v1_controller(::hearth_controller_v1 *controller, std::uint32_t) override
    {
        hearth_controller_v1_destroy(controller);
    }

    void hearth_shell_v1_display(::hearth_display_v1 *display, std::uint32_t) override
    {
        m_displays.push_back(std::make_unique<DisplayProxy>(m_host.m_controller, display));
    }

private:
    RecoveryHost &m_host;
    std::vector<std::unique_ptr<DisplayProxy>> m_displays;
};

RecoveryHost::RecoveryHost(RecoveryController &controller)
    : m_controller(controller)
    , m_primary(&m_engine, nullptr)
{
    // The client runs on without a window, as while a game is played.
    QGuiApplication::setQuitOnLastWindowClosed(false);
}

RecoveryHost::~RecoveryHost() = default;

bool RecoveryHost::bind()
{
    if (QGuiApplication::platformName() != QStringLiteral("wayland")) {
        qCCritical(lcHost) << "the client runs on Wayland only, not on" << QGuiApplication::platformName();
        return false;
    }
    m_protocol = std::make_unique<RecoveryProtocol>(*this);
    return m_protocol->bindGlobal();
}

bool RecoveryHost::load(::rust::Str locale, ::rust::Slice<const std::uint8_t> translation)
{
    QLocale::setDefault(QLocale(QString::fromUtf8(locale.data(), qsizetype(locale.size()))));
    if (!m_translator.load(translation.data(), static_cast<int>(translation.size()))) {
        qCCritical(lcHost) << "the translation cannot be read";
    }
    QCoreApplication::installTranslator(&m_translator);
    if (!prepare(m_primary, true)) {
        return false;
    }
    // Queued: showing a window can dispatch Wayland events, whose handlers
    // feed the controller, and must not re-enter it.
    connect(&m_controller, &RecoveryController::shownChanged, this, &RecoveryHost::place,
            Qt::QueuedConnection);
    connect(qGuiApp, &QGuiApplication::screenAdded, this, &RecoveryHost::place, Qt::QueuedConnection);
    // Before Qt would move the window to another screen.
    connect(qGuiApp, &QGuiApplication::screenRemoved, this,
            [this](QScreen *screen) { m_others.erase(screen); });
    return true;
}

void RecoveryHost::startWatchdog(std::int32_t intervalMs)
{
    connect(&m_watchdog, &QTimer::timeout, this, [] { notifyWatchdog(); });
    m_watchdog.start(intervalMs);
}

bool RecoveryHost::prepare(QQuickView &window, bool primary)
{
    // The compositor makes every window fullscreen, and moves one that names
    // no output with the primary output: the one there is shown as an ordinary
    // window, without the decorations that Qt would draw.
    window.setFlag(Qt::FramelessWindowHint);
    window.setResizeMode(QQuickView::SizeRootObjectToView);
    window.setInitialProperties({ { QStringLiteral("controller"), QVariant::fromValue(&m_controller) },
                                  { QStringLiteral("primary"), primary } });
    window.loadFromModule("Hearth.Recovery", "RecoveryWindow");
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

void RecoveryHost::place()
{
    if (!m_controller.getShown() || m_primaryOutput.isEmpty()) {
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
        connect(&m_primary, &QQuickWindow::frameSwapped, &m_controller, &RecoveryController::drawn,
                static_cast<Qt::ConnectionType>(Qt::QueuedConnection | Qt::SingleShotConnection));
        m_primary.show();
        m_protocol->show_home();
    }
}

bool RecoveryHost::eventFilter(QObject *watched, QEvent *event)
{
    if (event->type() != QEvent::KeyPress) {
        return QObject::eventFilter(watched, event);
    }
    const auto *key = static_cast<QKeyEvent *>(event);
    const auto button = buttonOfKey(key->key());
    if (button && !key->isAutoRepeat()) {
        m_controller.press(*button);
    }
    return true;
}

std::unique_ptr<RecoveryHost> newRecoveryHost(RecoveryController &controller)
{
    return std::make_unique<RecoveryHost>(controller);
}

std::unique_ptr<RecoveryController> newRecoveryController(RecoverySetup setup)
{
    return std::make_unique<RecoveryController>(std::move(setup));
}

} // namespace hearth

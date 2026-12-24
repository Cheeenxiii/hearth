#include "hearth-shell/program_keyboard.h"

#include "hearth-shell/src/bridge/controller.cxxqt.h"

#include <QtCore/QElapsedTimer>
#include <QtCore/QLoggingCategory>
#include <QtCore/QTemporaryFile>
#include <QtGui/QGuiApplication>
#include <QtWaylandClient/QWaylandClientExtensionTemplate>

#include <optional>
#include <utility>

#include "qwayland-input-method-unstable-v2.h"
#include "qwayland-virtual-keyboard-unstable-v1.h"

namespace hearth {

Q_LOGGING_CATEGORY(lcKeyboard, "hearth.keyboard")

class ProgramKeyboard::InputMethodManager
    : public QWaylandClientExtensionTemplate<InputMethodManager,
                                             &QtWayland::zwp_input_method_manager_v2::destroy>,
      public QtWayland::zwp_input_method_manager_v2
{
public:
    InputMethodManager()
        : QWaylandClientExtensionTemplate(1)
    {
        initialize();
    }
};

class ProgramKeyboard::VirtualKeyboardManager
    : public QWaylandClientExtensionTemplate<VirtualKeyboardManager>,
      public QtWayland::zwp_virtual_keyboard_manager_v1
{
public:
    VirtualKeyboardManager()
        : QWaylandClientExtensionTemplate(1)
    {
        initialize();
    }
};

// Whether the program has a field for text, and its way in.
class ProgramKeyboard::InputMethod : public QtWayland::zwp_input_method_v2
{
public:
    InputMethod(ShellController &controller, ::zwp_input_method_v2 *object)
        : QtWayland::zwp_input_method_v2(object)
        , m_controller(controller)
    {
    }

    ~InputMethod() override { destroy(); }

    bool hasField() const { return m_active; }

    void type(const QString &text)
    {
        commit_string(text);
        commit(m_serial);
    }

protected:
    void zwp_input_method_v2_activate() override { m_pending = true; }
    void zwp_input_method_v2_deactivate() override { m_pending = false; }

    // What came before takes effect together.
    void zwp_input_method_v2_done() override
    {
        ++m_serial;
        if (const auto active = std::exchange(m_pending, std::nullopt)) {
            m_active = *active;
            m_controller.programField(m_active);
        }
    }

    void zwp_input_method_v2_unavailable() override
    {
        qCCritical(lcKeyboard) << "the compositor has another input method";
    }

private:
    ShellController &m_controller;
    std::optional<bool> m_pending;
    bool m_active = false;
    // How many times the compositor said done.
    std::uint32_t m_serial = 0;
};

class ProgramKeyboard::VirtualKeyboard : public QtWayland::zwp_virtual_keyboard_v1
{
public:
    explicit VirtualKeyboard(::zwp_virtual_keyboard_v1 *object)
        : QtWayland::zwp_virtual_keyboard_v1(object)
    {
        m_clock.start();
    }

    ~VirtualKeyboard() override { destroy(); }

    bool setKeymap(const QByteArray &text)
    {
        QTemporaryFile file;
        // XKB reads up to a final zero.
        const qint64 size = text.size() + 1;
        if (!file.open() || file.write(text.constData(), size) != size || !file.flush()) {
            return false;
        }
        keymap(WL_KEYBOARD_KEYMAP_FORMAT_XKB_V1, file.handle(), static_cast<std::uint32_t>(size));
        return true;
    }

    void setShift(bool held)
    {
        constexpr std::uint32_t kShift = 1;
        modifiers(held ? kShift : 0, 0, 0, 0);
    }

    void press(std::uint32_t code, bool shift)
    {
        if (shift) {
            setShift(true);
        }
        for (const std::uint32_t state : { WL_KEYBOARD_KEY_STATE_PRESSED, WL_KEYBOARD_KEY_STATE_RELEASED }) {
            key(static_cast<std::uint32_t>(m_clock.elapsed()), code, state);
        }
        if (shift) {
            setShift(false);
        }
    }

private:
    QElapsedTimer m_clock;
};

ProgramKeyboard::ProgramKeyboard(ShellController &controller)
    : m_controller(controller)
    , m_inputMethods(std::make_unique<InputMethodManager>())
    , m_keyboards(std::make_unique<VirtualKeyboardManager>())
{
}

ProgramKeyboard::~ProgramKeyboard() = default;

bool ProgramKeyboard::bind()
{
    const auto *application = qGuiApp->nativeInterface<QNativeInterface::QWaylandApplication>();
    ::wl_seat *seat = application ? application->seat() : nullptr;
    if (!m_inputMethods->isActive() || !m_keyboards->isActive() || !seat) {
        return false;
    }
    m_inputMethod = std::make_unique<InputMethod>(m_controller, m_inputMethods->get_input_method(seat));
    m_keyboard = std::make_unique<VirtualKeyboard>(m_keyboards->create_virtual_keyboard(seat));
    return m_keyboard->setKeymap(m_controller.keymap().toUtf8());
}

void ProgramKeyboard::prepare()
{
    if (!m_keyboard->setKeymap(m_controller.keymap().toUtf8())) {
        qCWarning(lcKeyboard) << "cannot write the keymap: the program may keep another";
    }
    m_keyboard->setShift(false);
}

void ProgramKeyboard::type(const QString &character, std::uint32_t code, bool shift)
{
    if (!character.isEmpty() && m_inputMethod->hasField()) {
        m_inputMethod->type(character);
    } else {
        m_keyboard->press(code, shift);
    }
}

} // namespace hearth

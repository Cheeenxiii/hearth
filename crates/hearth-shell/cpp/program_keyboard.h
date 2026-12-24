#pragma once

#include <QtCore/QString>

#include <cstdint>
#include <memory>

namespace hearth {

class ShellController;

// Types into the program in front what the player presses on the on-screen
// keyboard. A program that asked for text, with text-input-v3, is given the
// characters; any other gets a key for each, as does every program for Enter,
// Backspace and the arrows. The compositor offers both protocols to the shell
// alone.
class ProgramKeyboard
{
public:
    explicit ProgramKeyboard(ShellController &controller);
    ~ProgramKeyboard();

    ProgramKeyboard(const ProgramKeyboard &) = delete;
    ProgramKeyboard &operator=(const ProgramKeyboard &) = delete;

    // False when the compositor does not offer the globals.
    bool bind();
    // The keyboard opens: the program is given its keymap ahead of the keys, again
    // each time, since one that started since the last has that of the seat.
    void prepare();
    // `character` is empty for a key that types none. `code` is an evdev code.
    void type(const QString &character, std::uint32_t code, bool shift);

private:
    class InputMethodManager;
    class InputMethod;
    class VirtualKeyboardManager;
    class VirtualKeyboard;

    ShellController &m_controller;
    // Each object is destroyed before its manager.
    std::unique_ptr<InputMethodManager> m_inputMethods;
    std::unique_ptr<VirtualKeyboardManager> m_keyboards;
    std::unique_ptr<InputMethod> m_inputMethod;
    std::unique_ptr<VirtualKeyboard> m_keyboard;
};

} // namespace hearth

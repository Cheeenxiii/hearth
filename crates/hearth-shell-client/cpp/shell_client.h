#pragma once

#include <QtCore/QList>
#include <QtCore/QObject>
#include <QtCore/QStringList>

#include <cstdint>

#include "hearth-design/src/bridge.cxxqt.h"
#include "hearth-shell-client/src/button.cxx.h"

namespace hearth {

// The controller of a program in the shell's place, as its WindowHost sees it.
// The host calls it from the Qt event loop only.
class ShellClient : public QObject
{
    Q_OBJECT

public:
    using QObject::QObject;

    // A button was pressed, on the controller of this id or, if it is negative,
    // on a keyboard.
    virtual void press(Button button, std::int64_t controller) = 0;
    // What is in front, a game or home, on bind and after each change.
    virtual void foreground(bool game) = 0;
    // What the hints show: the labels of the buttons, and whether the one that
    // confirms is the right one.
    virtual void hints(Controller::ButtonLabels labels, bool confirmsRight) = 0;
    // The primary output shows the first frame of its window.
    virtual void drawn() = 0;

    // The ids of the controllers, never used again, their names and the ids of
    // those that can vibrate, on bind and after each change.
    virtual void controllers(const QList<std::uint32_t> &, const QStringList &, const QList<std::uint32_t> &) { }
    // The raw input asked for with inputRequested starts.
    virtual void inputStarted() { }
    // What it tells: a button pressed, by its place, and an axis moved, as in
    // hearth_controller_input_v1.
    virtual void rawPress(Controller::ControllerButton) { }
    virtual void rawAxis(Axis, double) { }

Q_SIGNALS:
    // The client has something to show, from now on.
    void showRequested();
    // The client wants the raw input of this controller, which meanwhile presses
    // no button but HOME and the quick one. The input can end by itself, as when
    // the controller goes: asked for again, it starts again.
    void inputRequested(std::uint32_t controller);
    // The client wants no raw input any more.
    void inputNotNeeded();
    // This controller vibrates for a moment, if it can.
    void vibrationRequested(std::uint32_t controller);
    // The program is done, and ends there: the screen is the shell's.
    void leaveRequested();
};

} // namespace hearth

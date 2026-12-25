#pragma once

#include <QtCore/QString>

namespace hearth {

// The shorter side of the screen called `name`, in millimetres, as the machine
// gives it, whichever way up the panel is mounted; 0 for a screen that is gone.
double shorterSide(const QString &name);

} // namespace hearth

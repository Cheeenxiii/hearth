#pragma once

#include <memory>

#include "rust/cxx.h"

namespace hearth {

class ShellController;
struct ShellSetup;

std::unique_ptr<ShellController> newShellController(ShellSetup setup);

} // namespace hearth

#pragma once

#include <memory>

#include "hearth-shell-client/shell_client.h"

namespace hearth {

class RecoveryController;
struct RecoverySetup;

std::unique_ptr<RecoveryController> newRecoveryController(RecoverySetup setup);

} // namespace hearth

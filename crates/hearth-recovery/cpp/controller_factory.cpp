#include "hearth-recovery/controller_factory.h"

#include "hearth-recovery/src/bridge/controller.cxxqt.h"

namespace hearth {

std::unique_ptr<RecoveryController> newRecoveryController(RecoverySetup setup)
{
    return std::make_unique<RecoveryController>(std::move(setup));
}

} // namespace hearth

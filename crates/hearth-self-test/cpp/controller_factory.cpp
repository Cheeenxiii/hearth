#include "hearth-self-test/controller_factory.h"

#include "hearth-self-test/src/bridge/controller.cxxqt.h"

namespace hearth {

std::unique_ptr<SelfTestController> newSelfTestController(SelfTestSetup setup)
{
    return std::make_unique<SelfTestController>(std::move(setup));
}

} // namespace hearth

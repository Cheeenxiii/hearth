#pragma once

#include <memory>

#include "hearth-shell-client/shell_client.h"

namespace hearth {

class SelfTestController;
struct SelfTestSetup;

std::unique_ptr<SelfTestController> newSelfTestController(SelfTestSetup setup);

} // namespace hearth

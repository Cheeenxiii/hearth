#pragma once

#include "rust/cxx.h"

namespace hearth {

// The language of a locale, without its country, in itself and as it stands
// in a list: "Français". Throws if ICU has no names.
rust::String languageName(rust::Str locale);

// Whether the locale counts the hours of the day twice from 1 to 12. Throws
// if ICU does not know.
bool twelveHourClock(rust::Str locale);

} // namespace hearth

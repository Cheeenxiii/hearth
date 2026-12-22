#pragma once

#include <QtCore/QDateTime>

#include <unicode/timezone.h>

#include <cstdint>
#include <memory>

#include "rust/cxx.h"

namespace hearth {

struct City;
struct CivilTime;

// Everything the shell knows of a time zone but its choice, from ICU, so that
// the time shown and the time set never disagree. Moments are in milliseconds
// since the Unix epoch.

// The time zone `id` of the tz database. One that ICU does not know counts as
// UTC everywhere.
std::unique_ptr<icu::TimeZone> timeZone(const icu::UnicodeString &id);

// The date and time of a moment in a time zone.
QDateTime civil(const icu::TimeZone &zone, qint64 moment);

// The id that ICU gives a time zone and all its aliases; `id` itself if ICU
// does not know it.
rust::String canonicalTimeZone(rust::Str id);

CivilTime civilTime(rust::Str zone, std::int64_t moment);

// The moment of a date and time. A time that summer time skips counts from
// the offset before it, and so is as much later: 02:30 becomes 03:30. Of a
// time that comes twice, the first one. Throws if there is no such date or
// time.
std::int64_t moment(rust::Str zone, CivilTime civil);

// The city of any time zone. Throws if ICU has no names.
City city(rust::Str locale, rust::Str zone, std::int64_t moment);

// The cities of the time zones that ICU knows among `zones`, in the order of
// their names. Throws if ICU has no names or no order.
rust::Vec<City> cities(rust::Str locale, rust::Slice<const rust::String> zones,
                       std::int64_t moment);

} // namespace hearth

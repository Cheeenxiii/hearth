#pragma once

#include "hearth-shell/src/bridge/host.cxx.h"

#include <QtQuick/QQuickImageProvider>

namespace hearth {

// The covers that are not files of the library, as "image://cover/<id>", which
// `Covers` reads. An asynchronous Image has them read off the event loop.
class CoverProvider : public QQuickImageProvider
{
public:
    explicit CoverProvider(::rust::Box<Covers> covers);

    QImage requestImage(const QString &id, QSize *size, const QSize &requestedSize) override;

private:
    ::rust::Box<Covers> m_covers;
};

} // namespace hearth

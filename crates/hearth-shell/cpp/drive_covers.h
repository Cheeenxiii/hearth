#pragma once

#include "hearth-shell/src/bridge/host.cxx.h"

#include <QtQuick/QQuickImageProvider>

namespace hearth {

// The covers of the games found on USB drives, as
// "image://drive/<scan>/<position>". An asynchronous Image has them read off
// the event loop.
class DriveCovers : public QQuickImageProvider
{
public:
    explicit DriveCovers(::rust::Box<Finds> finds);

    QImage requestImage(const QString &id, QSize *size, const QSize &requestedSize) override;

private:
    ::rust::Box<Finds> m_finds;
};

} // namespace hearth

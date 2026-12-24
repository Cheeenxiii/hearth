#include "hearth-shell/drive_covers.h"

#include <QtCore/QBuffer>
#include <QtGui/QImageReader>

#include <utility>

namespace hearth {

namespace {

// The square of a cover of `size` that shows, as on the tiles of the library
// (GameTile.qml): without what `cover` leaves out, from the top. The whole
// cover when it leaves nothing out.
QRect shownPart(const DriveCover &cover, const QSize &size)
{
    const QRect whole(QPoint(0, 0), size);
    const int left = size.width() * cover.left / 1000;
    const int top = size.height() * cover.top / 1000;
    const int right = size.width() * cover.right / 1000;
    const int bottom = size.height() * cover.bottom / 1000;
    const QRect part = whole.adjusted(left, top, -right, -bottom);
    if (part == whole) {
        return whole;
    }
    const int side = qMin(part.width(), part.height());
    return QRect(part.x() + (part.width() - side) / 2, part.y(), side, side);
}

} // namespace

DriveCovers::DriveCovers(::rust::Box<Finds> finds)
    : QQuickImageProvider(QQuickImageProvider::Image)
    , m_finds(std::move(finds))
{
}

QImage DriveCovers::requestImage(const QString &id, QSize *size, const QSize &requestedSize)
{
    const DriveCover cover =
        m_finds->cover(id.section(u'/', 0, 0).toUInt(), id.section(u'/', 1, 1).toUInt());
    QByteArray bytes = QByteArray::fromRawData(reinterpret_cast<const char *>(cover.file.data()),
                                               static_cast<qsizetype>(cover.file.size()));
    QBuffer buffer(&bytes);
    QImageReader reader(&buffer);
    QSize natural = reader.size();
    if (natural.isValid()) {
        const QRect part = shownPart(cover, natural);
        if (part.size() != natural) {
            reader.setClipRect(part);
            natural = part.size();
        }
    }
    if (size) {
        *size = natural;
    }
    // Decoded no larger than needed to fill the size asked for.
    if (natural.isValid() && requestedSize.width() > 0 && requestedSize.height() > 0) {
        const QSize filling = natural.scaled(requestedSize, Qt::KeepAspectRatioByExpanding);
        if (filling.width() < natural.width()) {
            reader.setScaledSize(filling);
        }
    }
    return reader.read();
}

} // namespace hearth

#include "hearth-shell/home_window.h"

#include <QtGui/QGuiApplication>
#include <QtGui/QStyleHints>
#include <QtQuick/QQuickItem>

#include <utility>

namespace hearth {

namespace {

constexpr auto queuedOnce =
    static_cast<Qt::ConnectionType>(Qt::QueuedConnection | Qt::SingleShotConnection);
constexpr auto directOnce =
    static_cast<Qt::ConnectionType>(Qt::DirectConnection | Qt::SingleShotConnection);

} // namespace

HomeWindow::HomeWindow(QQmlEngine &engine)
    : QQuickView(&engine, nullptr)
{
    setFlag(Qt::FramelessWindowHint);
}

void HomeWindow::follow()
{
    // Queued: the content can become ready while the controller publishes a
    // change, and what follows feeds the controller and shows windows.
    connect(rootObject(), SIGNAL(readyChanged()), this, SLOT(contentReady()), queuedOnce);
    // At once: the very next frame counts. Behind a game no other follows,
    // since the compositor asks for none of a window it does not show.
    connect(rootObject(), SIGNAL(revealedChanged()), this, SLOT(revealedChanged()));
    connect(rootObject(), SIGNAL(coveredChanged()), this, SLOT(coveredChanged()));
    connect(rootObject(), SIGNAL(touchSlopChanged()), this, SLOT(touchSlopChanged()));
    touchSlopChanged();
}

void HomeWindow::open()
{
    rootObject()->setProperty("open", true);
}

bool HomeWindow::isPrepared() const
{
    return rootObject()->property("prepared").toBool();
}

void HomeWindow::contentReady()
{
    // Under a boot scene on screen, the content is rendered once before the
    // scene leaves: its first rendering would hold the fade up.
    if (rootObject()->property("shown").toBool()) {
        afterNextFrame([this] { setPrepared(); });
    } else {
        setPrepared();
    }
}

void HomeWindow::setPrepared()
{
    rootObject()->setProperty("prepared", true);
    Q_EMIT prepared();
}

void HomeWindow::revealedChanged()
{
    if (rootObject()->property("revealed").toBool()) {
        afterNextFrame([this] { Q_EMIT revealed(); });
    }
}

void HomeWindow::coveredChanged()
{
    if (rootObject()->property("covered").toBool()) {
        afterNextFrame([this] { Q_EMIT covered(); });
    }
}

void HomeWindow::touchSlopChanged()
{
    // Qt has one distance for every window; that of the primary output holds.
    if (const int slop = rootObject()->property("touchSlop").toInt(); slop > 0) {
        QGuiApplication::styleHints()->setStartDragDistance(slop);
    }
}

void HomeWindow::afterNextFrame(std::function<void()> then)
{
    // A frame synchronized before now may be swapped at any time: only one
    // synchronized from now on counts. That is told on the render thread.
    connect(this, &QQuickWindow::afterSynchronizing, this,
            [this, then = std::move(then)] {
                connect(this, &QQuickWindow::frameSwapped, this, then, queuedOnce);
            },
            directOnce);
    update();
}

} // namespace hearth

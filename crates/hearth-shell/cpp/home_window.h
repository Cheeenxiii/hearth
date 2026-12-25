#pragma once

#include <QtQuick/QQuickView>

#include <functional>

namespace hearth {

// The window of an output, a ShellWindow in QML: home or a companion, under
// the boot scene.
class HomeWindow : public QQuickView
{
    Q_OBJECT

public:
    explicit HomeWindow(QQmlEngine &engine);

    // Follows the ShellWindow, once it is loaded.
    void follow();
    // The library is open: loads the content.
    void open();
    // Whether the content can show without a wait.
    bool isPrepared() const;

Q_SIGNALS:
    void prepared();
    // A frame that shows the content is on its way to the screen.
    void revealed();
    // A frame with the boot scene of a console that restarts or powers off
    // is on its way to the screen.
    void covered();

private Q_SLOTS:
    void contentReady();
    void revealedChanged();
    void coveredChanged();
    void touchSlopChanged();

private:
    // Runs `then` once a frame with the present state of the scene has been
    // swapped.
    void afterNextFrame(std::function<void()> then);
    void setPrepared();
};

} // namespace hearth

#pragma once

#include <QScrollBar>
#include <QTimer>

namespace posthutch {

class PosthutchScrollBar : public QScrollBar {
    Q_OBJECT
    Q_PROPERTY(bool paneActive READ isPaneActive WRITE setPaneActive)

public:
    explicit PosthutchScrollBar(QWidget *parent = nullptr);
    explicit PosthutchScrollBar(Qt::Orientation orientation, QWidget *parent = nullptr);

    bool isPaneActive() const { return m_paneActive; }
    void setPaneActive(bool active);

    QSize sizeHint() const override;
    QSize minimumSizeHint() const override;

protected:
    void paintEvent(QPaintEvent *event) override;
    void mousePressEvent(QMouseEvent *event) override;
    void mouseMoveEvent(QMouseEvent *event) override;
    void mouseReleaseEvent(QMouseEvent *event) override;
    void enterEvent(QEnterEvent *event) override;
    void leaveEvent(QEvent *event) override;

private:
    enum class HitPart {
        None,
        TrackBefore,
        Thumb,
        TrackAfter,
        UpButton,
        DownButton
    };

    struct Layout {
        QRect trackRect;
        QRect thumbRect;
        QRect upBtnRect;
        QRect downBtnRect;
        bool hasThumb = false;
    };

    void init();
    int thickness() const;
    Layout computeLayout() const;
    HitPart hitTest(const QPoint &pos, const Layout &layout) const;
    void triggerPartAction(HitPart part);
    void updateGeometryForTheme();

    bool m_paneActive = false;
    bool m_hovered = false;
    HitPart m_hoverPart = HitPart::None;
    HitPart m_pressedPart = HitPart::None;

    int m_dragStartPos = 0;
    int m_dragStartValue = 0;

    QTimer m_repeatTimer;
    bool m_repeatInitialDelay = true;
};

} // namespace posthutch

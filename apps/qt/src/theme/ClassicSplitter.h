#pragma once

#include <QSplitter>
#include <QSplitterHandle>

namespace posthutch {

class ClassicSplitterHandle : public QSplitterHandle {
    Q_OBJECT

public:
    explicit ClassicSplitterHandle(Qt::Orientation orientation, QSplitter *parent);

protected:
    void paintEvent(QPaintEvent *event) override;
};

class ClassicSplitter : public QSplitter {
    Q_OBJECT

public:
    explicit ClassicSplitter(QWidget *parent = nullptr);
    explicit ClassicSplitter(Qt::Orientation orientation, QWidget *parent = nullptr);

protected:
    QSplitterHandle *createHandle() override;

private:
    void applyThemeHandleWidth();
};

} // namespace posthutch

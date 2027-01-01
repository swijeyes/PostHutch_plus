#pragma once

#include <QByteArray>
#include <QJsonObject>
#include <QJsonValue>
#include <QObject>
#include <QReadWriteLock>
#include <QString>

#include <atomic>
#include <cstdint>
#include <functional>
#include <memory>

struct PosthutchCoreHandle;

namespace posthutch {

struct InlinePartData {
    bool found = false;
    QString mimeType;
    QByteArray data;
};

struct AttachmentData {
    bool ok = false;
    QString filename;
    QString mimeType;
    QByteArray data;
};

class CoreBridge : public QObject {
    Q_OBJECT

public:
    explicit CoreBridge(QObject *parent = nullptr);
    ~CoreBridge() override;

    CoreBridge(const CoreBridge &) = delete;
    CoreBridge &operator=(const CoreBridge &) = delete;

    bool open(const QString &dataDir, bool useMemorySecrets = false, QString *outErr = nullptr);
    void close();
    bool isOpen() const;
    QString lastError() const { return m_lastError; }

    using CallCallback = std::function<void(const QJsonValue &result, const QString &err)>;

    QJsonValue call(const QString &method,
                    const QString &paramsJson = QStringLiteral("{}"),
                    QString *outErr = nullptr);

    QJsonValue call(const QString &method,
                    const QJsonObject &params,
                    QString *outErr = nullptr);

    void callAsync(const QString &method,
                   const QJsonObject &params,
                   QObject *receiver,
                   CallCallback callback);

    InlinePartData inlinePart(int64_t messageId,
                              const QString &contentId,
                              QString *outErr = nullptr);

    AttachmentData attachmentData(int64_t messageId,
                                  uint32_t index,
                                  QString *outErr = nullptr);

signals:
    void coreEventReceived(QJsonObject event);

private:
    struct HandleState {
        mutable QReadWriteLock lock;
        std::atomic<bool> closing{false};
        PosthutchCoreHandle *handle = nullptr;
    };

    static void eventTrampoline(const char *eventJson, void *userData);

    std::shared_ptr<HandleState> m_state;
    QString m_lastError;
};

} // namespace posthutch

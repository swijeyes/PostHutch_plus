#include "CoreBridge.h"

#include "posthutch_capi.h"

#include <QCoreApplication>
#include <QJsonArray>
#include <QJsonDocument>
#include <QMetaObject>
#include <QPointer>
#include <QReadLocker>
#include <QThreadPool>
#include <QWriteLocker>

#include <memory>
#include <thread>

namespace posthutch {

namespace {

struct PosthutchStringDeleter {
    void operator()(char *ptr) const noexcept {
        posthutch_string_free(ptr);
    }
};

using PosthutchStringPtr = std::unique_ptr<char, PosthutchStringDeleter>;

QString takeErrorString(char *rawErr) {
    PosthutchStringPtr guard(rawErr);
    return rawErr ? QString::fromUtf8(rawErr) : QString();
}

QJsonValue executeCoreCall(PosthutchCoreHandle *handle,
                           const QString &method,
                           const QByteArray &methodUtf8,
                           const QByteArray &paramsUtf8,
                           QString *outErr) {
    if (!handle) {
        if (outErr) {
            *outErr = QStringLiteral("Core is not open");
        }
        return QJsonValue();
    }

    char *rawJson = nullptr;
    char *rawErr = nullptr;
    const int rc = posthutch_core_call(handle,
                                   methodUtf8.constData(),
                                   paramsUtf8.constData(),
                                   &rawJson,
                                   &rawErr);
    PosthutchStringPtr jsonGuard(rawJson);
    const QString errStr = takeErrorString(rawErr);

    if (rc != 0) {
        if (outErr) {
            *outErr = errStr.isEmpty() ? QStringLiteral("Core call failed: %1").arg(method) : errStr;
        }
        return QJsonValue();
    }

    if (outErr) {
        outErr->clear();
    }
    if (!rawJson) {
        return QJsonValue::Null;
    }

    const QByteArray jsonBytes(rawJson);
    QJsonParseError parseErr;
    const QJsonDocument doc = QJsonDocument::fromJson(jsonBytes, &parseErr);
    if (parseErr.error != QJsonParseError::NoError) {
        if (outErr) {
            *outErr = QStringLiteral("Invalid JSON returned by %1: %2").arg(method, parseErr.errorString());
        }
        return QJsonValue();
    }

    if (doc.isObject()) {
        return doc.object();
    }
    if (doc.isArray()) {
        return doc.array();
    }
    return QJsonValue::Null;
}

} // namespace

CoreBridge::CoreBridge(QObject *parent)
    : QObject(parent)
    , m_state(std::make_shared<HandleState>()) {}

CoreBridge::~CoreBridge() {
    close();
}

void CoreBridge::eventTrampoline(const char *eventJson, void *userData) {
    if (!eventJson || !userData) {
        return;
    }
    auto *self = static_cast<CoreBridge *>(userData);
    const QByteArray copy(eventJson);
    QJsonParseError parseErr;
    const QJsonDocument doc = QJsonDocument::fromJson(copy, &parseErr);
    if (parseErr.error != QJsonParseError::NoError || !doc.isObject()) {
        return;
    }
    const QJsonObject obj = doc.object();
    QMetaObject::invokeMethod(
        self,
        [self, obj]() { emit self->coreEventReceived(obj); },
        Qt::QueuedConnection);
}

bool CoreBridge::open(const QString &dataDir, bool useMemorySecrets, QString *outErr) {
    close();
    m_lastError.clear();

    const QByteArray dirUtf8 = dataDir.toUtf8();
    char *rawErr = nullptr;
    PosthutchCoreHandle *newHandle = posthutch_core_open(dirUtf8.constData(),
                                                 useMemorySecrets ? 1 : 0,
                                                 &CoreBridge::eventTrampoline,
                                                 this,
                                                 &rawErr);
    if (!newHandle) {
        m_lastError = takeErrorString(rawErr);
        if (m_lastError.isEmpty()) {
            m_lastError = QStringLiteral("Failed to open Posthutch+ core");
        }
        if (outErr) {
            *outErr = m_lastError;
        }
        return false;
    }
    if (rawErr) {
        posthutch_string_free(rawErr);
    }
    {
        QWriteLocker lock(&m_state->lock);
        m_state->closing.store(false);
        m_state->handle = newHandle;
    }
    return true;
}

void CoreBridge::close() {
    auto state = m_state;
    if (!state) {
        return;
    }
    state->closing.store(true);

    // Try briefly to acquire the write lock and close synchronously.
    if (state->lock.tryLockForWrite(400)) {
        PosthutchCoreHandle *h = state->handle;
        state->handle = nullptr;
        state->lock.unlock();
        if (h) {
            posthutch_core_close(h);
        }
        return;
    }

    // In-flight background network calls are still holding a read lock.
    // Detach a cleanup thread so app quit / close never blocks the main thread,
    // and swap in a fresh HandleState in case open() is called again.
    m_state = std::make_shared<HandleState>();
    std::thread([state = std::move(state)]() {
        QWriteLocker lock(&state->lock);
        PosthutchCoreHandle *h = state->handle;
        state->handle = nullptr;
        lock.unlock();
        if (h) {
            posthutch_core_close(h);
        }
    }).detach();
}

bool CoreBridge::isOpen() const {
    if (!m_state || m_state->closing.load()) {
        return false;
    }
    QReadLocker lock(&m_state->lock);
    return m_state->handle != nullptr;
}

QJsonValue CoreBridge::call(const QString &method,
                            const QString &paramsJson,
                            QString *outErr) {
    if (!m_state || m_state->closing.load()) {
        const QString err = QStringLiteral("Core is closing");
        m_lastError = err;
        if (outErr) {
            *outErr = err;
        }
        return QJsonValue();
    }

    const QByteArray methodUtf8 = method.toUtf8();
    const QByteArray paramsUtf8 = paramsJson.isEmpty() ? QByteArrayLiteral("{}") : paramsJson.toUtf8();

    QString err;
    QJsonValue val;
    {
        QReadLocker lock(&m_state->lock);
        val = executeCoreCall(m_state->handle, method, methodUtf8, paramsUtf8, &err);
    }

    m_lastError = err;
    if (outErr) {
        *outErr = err;
    }
    return val;
}

QJsonValue CoreBridge::call(const QString &method,
                            const QJsonObject &params,
                            QString *outErr) {
    const QByteArray compact = QJsonDocument(params).toJson(QJsonDocument::Compact);
    return call(method, QString::fromUtf8(compact), outErr);
}

void CoreBridge::callAsync(const QString &method,
                           const QJsonObject &params,
                           QObject *receiver,
                           CallCallback callback) {
    const QByteArray methodUtf8 = method.toUtf8();
    const QByteArray paramsUtf8 = QJsonDocument(params).toJson(QJsonDocument::Compact);
    QPointer<QObject> guard(receiver);
    auto state = m_state;

    QThreadPool::globalInstance()->start(
        [state = std::move(state), method, methodUtf8, paramsUtf8, guard, cb = std::move(callback)]() mutable {
            if (!state || state->closing.load()) {
                return;
            }
            QString err;
            QJsonValue val;
            {
                QReadLocker lock(&state->lock);
                if (state->closing.load()) {
                    return;
                }
                val = executeCoreCall(state->handle, method, methodUtf8, paramsUtf8, &err);
            }

            if (cb && !state->closing.load()) {
                if (QCoreApplication *app = QCoreApplication::instance()) {
                    QMetaObject::invokeMethod(
                        app,
                        [guard, cb = std::move(cb), val, err]() {
                            if (guard && cb) {
                                cb(val, err);
                            }
                        },
                        Qt::QueuedConnection);
                }
            }
        });
}

InlinePartData CoreBridge::inlinePart(int64_t messageId,
                                      const QString &contentId,
                                      QString *outErr) {
    InlinePartData result;
    const QByteArray cidUtf8 = contentId.toUtf8();
    char *rawMime = nullptr;
    uint8_t *rawData = nullptr;
    size_t rawLen = 0;
    char *rawErr = nullptr;
    int rc = 0;

    {
        QReadLocker lock(&m_state->lock);
        if (!m_state->handle) {
            m_lastError = QStringLiteral("Core is not open");
            if (outErr) {
                *outErr = m_lastError;
            }
            return result;
        }

        rc = posthutch_core_inline_part(m_state->handle,
                                    messageId,
                                    cidUtf8.constData(),
                                    &rawMime,
                                    &rawData,
                                    &rawLen,
                                    &rawErr);
    }
    PosthutchStringPtr mimeGuard(rawMime);
    const QString errStr = takeErrorString(rawErr);

    if (rc != 0) {
        if (rawData) {
            posthutch_bytes_free(rawData, rawLen);
        }
        m_lastError = errStr.isEmpty() ? QStringLiteral("Failed to load inline part") : errStr;
        if (outErr) {
            *outErr = m_lastError;
        }
        return result;
    }

    m_lastError.clear();
    if (rawData && rawLen > 0) {
        result.found = true;
        result.mimeType = rawMime ? QString::fromUtf8(rawMime) : QString();
        result.data = QByteArray(reinterpret_cast<const char *>(rawData), static_cast<qsizetype>(rawLen));
        posthutch_bytes_free(rawData, rawLen);
    } else if (rawData) {
        posthutch_bytes_free(rawData, rawLen);
    }

    return result;
}

AttachmentData CoreBridge::attachmentData(int64_t messageId,
                                          uint32_t index,
                                          QString *outErr) {
    AttachmentData result;
    char *rawFilename = nullptr;
    char *rawMime = nullptr;
    uint8_t *rawData = nullptr;
    size_t rawLen = 0;
    char *rawErr = nullptr;
    int rc = 0;

    {
        QReadLocker lock(&m_state->lock);
        if (!m_state->handle) {
            m_lastError = QStringLiteral("Core is not open");
            if (outErr) {
                *outErr = m_lastError;
            }
            return result;
        }

        rc = posthutch_core_attachment_data(m_state->handle,
                                        messageId,
                                        index,
                                        &rawFilename,
                                        &rawMime,
                                        &rawData,
                                        &rawLen,
                                        &rawErr);
    }
    PosthutchStringPtr filenameGuard(rawFilename);
    PosthutchStringPtr mimeGuard(rawMime);
    const QString errStr = takeErrorString(rawErr);

    if (rc != 0) {
        if (rawData) {
            posthutch_bytes_free(rawData, rawLen);
        }
        m_lastError = errStr.isEmpty() ? QStringLiteral("Failed to load attachment data") : errStr;
        if (outErr) {
            *outErr = m_lastError;
        }
        return result;
    }

    m_lastError.clear();
    result.ok = true;
    result.filename = rawFilename ? QString::fromUtf8(rawFilename) : QString();
    result.mimeType = rawMime ? QString::fromUtf8(rawMime) : QString();
    if (rawData && rawLen > 0) {
        result.data = QByteArray(reinterpret_cast<const char *>(rawData), static_cast<qsizetype>(rawLen));
    }
    if (rawData) {
        posthutch_bytes_free(rawData, rawLen);
    }

    return result;
}

} // namespace posthutch

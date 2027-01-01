#pragma once

#include "theme/Appearance.h"

#include <QDialog>
#include <QJsonArray>
#include <QJsonObject>
#include <QVector>

class QButtonGroup;
class QCheckBox;
class QComboBox;
class QGroupBox;
class QLabel;
class QLineEdit;
class QListWidget;
class QPlainTextEdit;
class QPushButton;
class QRadioButton;
class QScrollArea;
class QSlider;
class QSpinBox;
class QStackedWidget;
class QToolButton;
class QVBoxLayout;
class QWidget;

namespace posthutch {

class CoreBridge;

class PreferencesDialog : public QDialog {
    Q_OBJECT

public:
    explicit PreferencesDialog(CoreBridge *core, QWidget *parent = nullptr);

    void selectTab(int index);
    void selectAppearanceTab() { selectTab(1); }
    void refreshAccounts();
    void applyTheme();

signals:
    void messageZoomChanged(int zoomPercent);
    void composeZoomChanged(int zoomPercent);
    void accountsChanged();

protected:
    void closeEvent(QCloseEvent *event) override;
    void hideEvent(QHideEvent *event) override;

private:
    enum TabIndex {
        TabAccounts = 0,
        TabAppearance = 1,
        TabComposing = 2,
        TabFilters = 3,
        TabNotifications = 4,
        TabKeys = 5
    };

    struct IconOptionRow {
        ToolbarIconStyle style;
        QRadioButton *radio = nullptr;
        QWidget *strip = nullptr;
        QVector<QLabel *> iconLabels;
        QWidget *card = nullptr;
    };

    struct ScrollWeightSwatch {
        ScrollWeight weight;
        QToolButton *button = nullptr;
    };

    struct FilterDraft {
        bool enabled = true;
        QString field = QStringLiteral("from"); // from | to | subject
        QString contains;
        QString actionKind; // "" | "move" | "flag" | "mark_read"
        qint64 moveMailboxId = 0;
    };

    struct AccountEntry {
        qint64 id = 0;
        QJsonObject config;
        QString label() const;
        QString email() const;
        QString kind() const;
    };

    struct MailboxEntry {
        qint64 id = 0;
        QString label;
    };

    QWidget *buildToolbarBar();
    QWidget *buildAccountsTab();
    QWidget *buildAppearanceTab();
    QWidget *buildComposingTab();
    QWidget *buildFiltersTab();
    QWidget *buildNotificationsTab();
    QWidget *buildKeysTab();

    void syncControlsFromSettings();
    void updateConditionalControls();
    void refreshIconPreviews();
    void refreshUnreadPreview();
    void refreshScrollSwatches();
    void refreshTabBarStyle();

    // Accounts
    void loadAccountIntoEditor(int row);
    void clearAccountEditor();
    void saveSelectedAccount();
    void syncSelectedAccount();
    void openAddAccountDialog();
    void removeSelectedAccount();
    QJsonObject buildConfigFromEditor(bool *ok, QString *errOut) const;

    // Composing
    void populateAccountCombos();
    void loadSignatureForSelectedAccount();
    void saveSignatureForSelectedAccount();
    void updateSignatureByteCount();
    void updateUndoDelayLabel();
    void updateComposeFontLabel();

    // Filters
    void loadFiltersForSelectedAccount();
    void rebuildFilterRows();
    void saveFiltersForSelectedAccount();
    void fetchMailboxesForAccount(qint64 accountId);

    // Keys
    void loadPinePuristMode();

    CoreBridge *m_core = nullptr;
    bool m_updatingControls = false;

    // Top icon+label toolbar
    QWidget *m_tabBar = nullptr;
    QVector<QToolButton *> m_tabButtons;
    QButtonGroup *m_tabGroup = nullptr;
    QStackedWidget *m_stack = nullptr;
    QWidget *m_bottomLine = nullptr;

    // Accounts tab
    QVector<AccountEntry> m_accounts;
    QListWidget *m_accountsList = nullptr;
    QPushButton *m_addAccountBtn = nullptr;
    QPushButton *m_listRemoveAccountBtn = nullptr;
    QWidget *m_editorPane = nullptr;
    QStackedWidget *m_editorStack = nullptr;
    QLabel *m_editorEmptyLabel = nullptr;
    QWidget *m_editorFormWrap = nullptr;
    QLabel *m_acctTypeValue = nullptr;
    QLineEdit *m_acctEmail = nullptr;
    QLineEdit *m_acctName = nullptr;
    QLineEdit *m_acctDisplayName = nullptr;
    QLineEdit *m_inHost = nullptr;
    QSpinBox *m_inPort = nullptr;
    QComboBox *m_inSecurity = nullptr;
    QLineEdit *m_inUser = nullptr;
    QWidget *m_popRetentionRow = nullptr;
    QComboBox *m_popRetentionMode = nullptr;
    QSpinBox *m_popRetentionDays = nullptr;
    QComboBox *m_syncCadenceCombo = nullptr;
    QSpinBox *m_syncCustomMinutes = nullptr;
    QWidget *m_imapPushWrap = nullptr;
    QCheckBox *m_imapPushCheck = nullptr;
    QLabel *m_imapPushCaption = nullptr;
    QCheckBox *m_smtpEnabled = nullptr;
    QWidget *m_smtpFields = nullptr;
    QLineEdit *m_smtpHost = nullptr;
    QSpinBox *m_smtpPort = nullptr;
    QComboBox *m_smtpSecurity = nullptr;
    QLineEdit *m_smtpUser = nullptr;
    QLineEdit *m_newPassword = nullptr;
    QCheckBox *m_acctLoadRemoteImages = nullptr;
    QComboBox *m_acctArchiveFolderCombo = nullptr;
    QComboBox *m_acctSpamFolderCombo = nullptr;
    QComboBox *m_acctTrashFolderCombo = nullptr;
    QLabel *m_accountsStatus = nullptr;
    QLabel *m_editorFeedback = nullptr;
    QPushButton *m_syncAccountBtn = nullptr;
    QPushButton *m_saveAccountBtn = nullptr;
    QPushButton *m_removeAccountBtn = nullptr;
    qint64 m_editingAccountId = 0;

    // Appearance tab
    QRadioButton *m_themeClassic = nullptr;
    QRadioButton *m_themeModern = nullptr;
    QRadioButton *m_themeUltra = nullptr;
    QComboBox *m_classicSchemeCombo = nullptr;
    QLabel *m_classicSchemeCaption = nullptr;
    QRadioButton *m_drawerLeft = nullptr;
    QRadioButton *m_drawerRight = nullptr;
    QLabel *m_drawerCaption = nullptr;
    QComboBox *m_modeCombo = nullptr;
    QVector<IconOptionRow> m_iconRows;
    QGroupBox *m_iconGroup = nullptr;
    QLabel *m_iconCaption = nullptr;
    QRadioButton *m_folderFlat = nullptr;
    QRadioButton *m_folderClassic = nullptr;
    QRadioButton *m_folderHeritage = nullptr;
    QLabel *m_folderCaption = nullptr;
    QComboBox *m_scrollStyleCombo = nullptr;
    QComboBox *m_scrollArrowsCombo = nullptr;
    QWidget *m_scrollSwatchRow = nullptr;
    QVector<ScrollWeightSwatch> m_scrollSwatches;
    QLabel *m_scrollCaption = nullptr;
    QRadioButton *m_colOverflowScroll = nullptr;
    QRadioButton *m_colOverflowFit = nullptr;
    QRadioButton *m_unreadPills = nullptr;
    QRadioButton *m_unreadPlain = nullptr;
    QWidget *m_unreadPreviewBox = nullptr;
    QLabel *m_unreadPreviewBadge = nullptr;
    QComboBox *m_textSizeCombo = nullptr;
    QComboBox *m_headerLabelSizeCombo = nullptr;
    QComboBox *m_headerLabelWeightCombo = nullptr;
    QLabel *m_headerLabelCaption = nullptr;
    QRadioButton *m_toolbarTrackSidebar = nullptr;
    QRadioButton *m_toolbarOneRun = nullptr;
    QLabel *m_toolbarCaption = nullptr;
    QComboBox *m_paneCombo = nullptr;
    QRadioButton *m_sidebarByAccount = nullptr;
    QRadioButton *m_sidebarWithSmart = nullptr;
    QCheckBox *m_showDockBadgeCheck = nullptr;
    QCheckBox *m_showFavoritesCheck = nullptr;
    QSpinBox *m_sidebarTextSizeSpin = nullptr;
    QSpinBox *m_sidebarIconSizeSpin = nullptr;
    QComboBox *m_messageZoomCombo = nullptr;
    QComboBox *m_composeZoomCombo = nullptr;

    // Composing tab
    QComboBox *m_composeAccountCombo = nullptr;
    QLabel *m_composeNoAccountsLabel = nullptr;
    QWidget *m_composeSigArea = nullptr;
    QPlainTextEdit *m_signatureEdit = nullptr;
    QCheckBox *m_prependSigSepCheck = nullptr;
    QLabel *m_signatureBytesLabel = nullptr;
    QLabel *m_signatureStatusLabel = nullptr;
    QPushButton *m_saveSignatureBtn = nullptr;
    QSlider *m_undoDelaySlider = nullptr;
    QLabel *m_undoDelayDesc = nullptr;
    QCheckBox *m_spellCheckCheck = nullptr;
    QLabel *m_composeFontLabel = nullptr;
    QCheckBox *m_useMacContactsCheck = nullptr;
    QPushButton *m_checkContactsBtn = nullptr;
    QLabel *m_contactsStatusLabel = nullptr;
    QLineEdit *m_attachmentsDirEdit = nullptr;
    QString m_savedSignature;

    // Filters tab
    QComboBox *m_filterAccountCombo = nullptr;
    QPushButton *m_addFilterBtn = nullptr;
    QLabel *m_filtersEmptyLabel = nullptr;
    QScrollArea *m_filtersScroll = nullptr;
    QWidget *m_filtersListWidget = nullptr;
    QVBoxLayout *m_filtersListLayout = nullptr;
    QLabel *m_filtersFeedback = nullptr;
    QPushButton *m_revertFiltersBtn = nullptr;
    QPushButton *m_saveFiltersBtn = nullptr;
    QVector<FilterDraft> m_filterDrafts;
    QVector<FilterDraft> m_savedFilterDrafts;
    QVector<MailboxEntry> m_filterMoveTargets;

    // Notifications tab
    QCheckBox *m_notifEnabledCheck = nullptr;
    QCheckBox *m_notifDetailsCheck = nullptr;

    // Keys tab
    QCheckBox *m_pinePuristCheck = nullptr;
    QLabel *m_keysErrorLabel = nullptr;
};

} // namespace posthutch

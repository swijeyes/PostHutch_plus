#include "IconSet.h"

#include <QByteArray>
#include <QGuiApplication>
#include <QHash>
#include <QMutex>
#include <QMutexLocker>
#include <QPainter>
#include <QScreen>
#include <QSvgRenderer>

#include <cstdint>

namespace posthutch {

namespace {

QMutex g_cacheMutex;
QHash<QString, QPixmap> g_pixmapCache;

struct IconPalette {
    double sw = 1.4;
    QString trayFill;
    QString trayStroke;
    QString getArrow;
    QString envFill;
    QString envStroke;
    QString penFill;
    QString penStroke;
    QString repFill;
    QString repStroke;
    QString fwdFill;
    QString fwdStroke;
    QString arcTop;
    QString arcFill;
    QString arcStroke;
    QString pole;
    QString flagFill;
    QString flagStroke;
    QString moveFill;
    QString moveStroke;
    QString moveArrow;
    QString delFill;
    QString delLid;
    QString delStroke;
    QString mbxFill;
    QString mbxStroke;
    QString findFill;
    QString findStroke;
    QString sendFill;
    QString sendStroke;
    QString attachStroke;
    QString lipsFill;
    QString lipsStroke;
    QString lipsHighlight;
    QString personFill;
    QString personStroke;
    QString badgeFill;
    QString bookFill;
    QString bookStroke;
    QString fontInk;
    QString saveFill;
    QString saveStroke;
};

IconPalette iconPaletteFor(ToolbarIconStyle style, bool dark) {
    const QString ink = dark ? QStringLiteral("#d8dce6") : QStringLiteral("#3a414e");
    const QString softFill = dark ? QStringLiteral("#353944")
                                  : QStringLiteral("#eef1f6");
    IconPalette p;

    switch (style) {
    case ToolbarIconStyle::SnowLeopardClassic: // Option A
        p.sw = 1.4;
        p.trayFill = QStringLiteral("#4f83cf"); p.trayStroke = QStringLiteral("#28508e");
        p.getArrow = QStringLiteral("#2f8a47");
        p.envFill = QStringLiteral("#f3f6fb"); p.envStroke = QStringLiteral("#5d6f89");
        p.penFill = QStringLiteral("#e5a93c"); p.penStroke = QStringLiteral("#855a14");
        p.repFill = QStringLiteral("#4b84d8"); p.repStroke = QStringLiteral("#224e8f");
        p.fwdFill = QStringLiteral("#46a35b"); p.fwdStroke = QStringLiteral("#216332");
        p.arcTop = QStringLiteral("#c79a63"); p.arcFill = QStringLiteral("#d9b07d");
        p.arcStroke = QStringLiteral("#754f22");
        p.pole = ink; p.flagFill = QStringLiteral("#e5483a"); p.flagStroke = QStringLiteral("#8f2119");
        p.moveFill = QStringLiteral("#ecc262"); p.moveStroke = QStringLiteral("#916d1d");
        p.moveArrow = QStringLiteral("#265496");
        p.delFill = QStringLiteral("#9da7b5"); p.delLid = QStringLiteral("#828d9c");
        p.delStroke = QStringLiteral("#4f5866");
        p.mbxFill = QStringLiteral("#689ce0"); p.mbxStroke = QStringLiteral("#2b5796");
        p.findFill = QStringLiteral("#dce8fb"); p.findStroke = QStringLiteral("#2c5aa0");
        p.sendFill = QStringLiteral("#46a35b"); p.sendStroke = QStringLiteral("#216332");
        p.attachStroke = ink;
        p.lipsFill = QStringLiteral("#e2434b"); p.lipsStroke = QStringLiteral("#8e1c24"); p.lipsHighlight = QStringLiteral("#ff9ea4");
        p.personFill = QStringLiteral("#689ce0"); p.personStroke = QStringLiteral("#2b5796"); p.badgeFill = QStringLiteral("#2f8a47");
        p.bookFill = QStringLiteral("#d9b07d"); p.bookStroke = QStringLiteral("#754f22");
        p.fontInk = ink;
        p.saveFill = QStringLiteral("#5a8fd6"); p.saveStroke = QStringLiteral("#264f8a");
        break;

    case ToolbarIconStyle::MutedEditorial: // Option B
        p.sw = 1.4;
        p.trayFill = QStringLiteral("#6d8ab0"); p.trayStroke = QStringLiteral("#3c526e");
        p.getArrow = QStringLiteral("#4c8563");
        p.envFill = QStringLiteral("#e8ecf2"); p.envStroke = QStringLiteral("#5e6775");
        p.penFill = QStringLiteral("#c9a76a"); p.penStroke = QStringLiteral("#755e33");
        p.repFill = QStringLiteral("#6b8cb8"); p.repStroke = QStringLiteral("#3a5373");
        p.fwdFill = QStringLiteral("#6d9b7b"); p.fwdStroke = QStringLiteral("#3a5e46");
        p.arcTop = QStringLiteral("#a89176"); p.arcFill = QStringLiteral("#bca68c");
        p.arcStroke = QStringLiteral("#63523f");
        p.pole = ink; p.flagFill = QStringLiteral("#c7665c"); p.flagStroke = QStringLiteral("#7a3730");
        p.moveFill = QStringLiteral("#ccb47a"); p.moveStroke = QStringLiteral("#78663a");
        p.moveArrow = QStringLiteral("#3c526e");
        p.delFill = QStringLiteral("#969da8"); p.delLid = QStringLiteral("#7f8794");
        p.delStroke = QStringLiteral("#4e545e");
        p.mbxFill = QStringLiteral("#7c98bd"); p.mbxStroke = QStringLiteral("#3c526e");
        p.findFill = QStringLiteral("#d6dfeb"); p.findStroke = QStringLiteral("#485d78");
        p.sendFill = QStringLiteral("#6d9b7b"); p.sendStroke = QStringLiteral("#3a5e46");
        p.attachStroke = QStringLiteral("#485d78");
        p.lipsFill = QStringLiteral("#c95a5c"); p.lipsStroke = QStringLiteral("#7a2d30"); p.lipsHighlight = QStringLiteral("#e8a3a5");
        p.personFill = QStringLiteral("#7c98bd"); p.personStroke = QStringLiteral("#3c526e"); p.badgeFill = QStringLiteral("#4c8563");
        p.bookFill = QStringLiteral("#bca68c"); p.bookStroke = QStringLiteral("#63523f");
        p.fontInk = ink;
        p.saveFill = QStringLiteral("#6d8ab0"); p.saveStroke = QStringLiteral("#3c526e");
        break;

    case ToolbarIconStyle::ArchitecturalLine: // Option F
        p.sw = 1.5;
        p.trayFill = softFill; p.trayStroke = ink;
        p.getArrow = dark ? QStringLiteral("#5ec279") : QStringLiteral("#2a7d43");
        p.envFill = softFill; p.envStroke = ink;
        p.penFill = dark ? QStringLiteral("#c99b44") : QStringLiteral("#e0ab43"); p.penStroke = ink;
        p.repFill = softFill; p.repStroke = ink;
        p.fwdFill = softFill; p.fwdStroke = ink;
        p.arcTop = softFill; p.arcFill = softFill; p.arcStroke = ink;
        p.pole = ink; p.flagFill = QStringLiteral("#d94436"); p.flagStroke = ink;
        p.moveFill = softFill; p.moveStroke = ink;
        p.moveArrow = dark ? QStringLiteral("#6ea8ff") : QStringLiteral("#265eb5");
        p.delFill = softFill; p.delLid = softFill; p.delStroke = ink;
        p.mbxFill = softFill; p.mbxStroke = ink;
        p.findFill = softFill; p.findStroke = ink;
        p.sendFill = softFill; p.sendStroke = dark ? QStringLiteral("#5ec279") : QStringLiteral("#2a7d43");
        p.attachStroke = ink;
        p.lipsFill = QStringLiteral("#d9444c"); p.lipsStroke = ink; p.lipsHighlight = QStringLiteral("#f7a6ab");
        p.personFill = softFill; p.personStroke = ink; p.badgeFill = dark ? QStringLiteral("#5ec279") : QStringLiteral("#2a7d43");
        p.bookFill = softFill; p.bookStroke = ink;
        p.fontInk = ink;
        p.saveFill = softFill; p.saveStroke = ink;
        break;

    case ToolbarIconStyle::SoftDuotone: // Option D (default)
    default:
        p.sw = 1.6;
        p.trayFill = dark ? QStringLiteral("#243b5c") : QStringLiteral("#cfe0fc");
        p.trayStroke = ink;
        p.getArrow = dark ? QStringLiteral("#4ade80") : QStringLiteral("#16a34a");
        p.envFill = dark ? QStringLiteral("#2f3542") : QStringLiteral("#e2e8f0");
        p.envStroke = ink;
        p.penFill = dark ? QStringLiteral("#4a3b22") : QStringLiteral("#fde6b0");
        p.penStroke = ink;
        p.repFill = dark ? QStringLiteral("#243b5c") : QStringLiteral("#cfe0fc");
        p.repStroke = ink;
        p.fwdFill = dark ? QStringLiteral("#203d2e") : QStringLiteral("#ccf2da");
        p.fwdStroke = ink;
        p.arcTop = dark ? QStringLiteral("#4a3b22") : QStringLiteral("#fde6b0");
        p.arcFill = dark ? QStringLiteral("#3b2f1b") : QStringLiteral("#fef3d6");
        p.arcStroke = ink;
        p.pole = ink;
        p.flagFill = dark ? QStringLiteral("#4c262a") : QStringLiteral("#fbd0d0");
        p.flagStroke = ink;
        p.moveFill = dark ? QStringLiteral("#483e22") : QStringLiteral("#fef0b5");
        p.moveStroke = ink;
        p.moveArrow = dark ? QStringLiteral("#60a5fa") : QStringLiteral("#2563eb");
        p.delFill = dark ? QStringLiteral("#2f3542") : QStringLiteral("#e2e8f0");
        p.delLid = dark ? QStringLiteral("#3d4454") : QStringLiteral("#cbd5e1");
        p.delStroke = ink;
        p.mbxFill = dark ? QStringLiteral("#243b5c") : QStringLiteral("#cfe0fc");
        p.mbxStroke = ink;
        p.findFill = dark ? QStringLiteral("#1e314d") : QStringLiteral("#dce8fb");
        p.findStroke = ink;
        p.sendFill = dark ? QStringLiteral("#203d2e") : QStringLiteral("#ccf2da");
        p.sendStroke = ink;
        p.attachStroke = ink;
        p.lipsFill = dark ? QStringLiteral("#e0535b") : QStringLiteral("#e64a55");
        p.lipsStroke = dark ? QStringLiteral("#ffb3b8") : QStringLiteral("#8f1e28");
        p.lipsHighlight = dark ? QStringLiteral("#ffbfc3") : QStringLiteral("#ff9ea6");
        p.personFill = dark ? QStringLiteral("#243b5c") : QStringLiteral("#cfe0fc");
        p.personStroke = ink;
        p.badgeFill = dark ? QStringLiteral("#4ade80") : QStringLiteral("#16a34a");
        p.bookFill = dark ? QStringLiteral("#4a3b22") : QStringLiteral("#fde6b0");
        p.bookStroke = ink;
        p.fontInk = ink;
        p.saveFill = dark ? QStringLiteral("#243b5c") : QStringLiteral("#cfe0fc");
        p.saveStroke = ink;
        break;
    }

    return p;
}

QString standardToolbarSvg(ToolbarIconId id, const IconPalette &p) {
    const QString sw = QString::number(p.sw, 'f', 1);
    switch (id) {
    case ToolbarIconId::GetMail:
        return QStringLiteral(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 28 28\">"
            "<path d=\"M4 15h6l2 3h4l2-3h6v8H4z\" fill=\"%1\" stroke=\"%2\" stroke-width=\"%3\" stroke-linejoin=\"round\"/>"
            "<path d=\"M14 4v10m-4.2-4.2L14 14l4.2-4.2\" fill=\"none\" stroke=\"%4\" stroke-width=\"2.2\" stroke-linecap=\"round\" stroke-linejoin=\"round\"/>"
            "</svg>").arg(p.trayFill, p.trayStroke, sw, p.getArrow);

    case ToolbarIconId::Compose:
        return QStringLiteral(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 28 28\">"
            "<rect x=\"3\" y=\"6\" width=\"19\" height=\"15\" rx=\"1.8\" fill=\"%1\" stroke=\"%2\" stroke-width=\"%3\"/>"
            "<path d=\"M3.5 7l9 6.5 9-6.5\" fill=\"none\" stroke=\"%2\" stroke-width=\"1.3\"/>"
            "<path d=\"M13.5 19.5l9.5-10 2.5 2.5-9.5 10-3.5 1z\" fill=\"%4\" stroke=\"%5\" stroke-width=\"1.2\" stroke-linejoin=\"round\"/>"
            "</svg>").arg(p.envFill, p.envStroke, sw, p.penFill, p.penStroke);

    case ToolbarIconId::Reply:
        return QStringLiteral(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 28 28\">"
            "<path d=\"M12.5 6.5L4 13.5l8.5 7v-4.2c5.5 0 9 1.6 11.5 6.2-.9-7-5-11.3-11.5-11.3V6.5z\" fill=\"%1\" stroke=\"%2\" stroke-width=\"%3\" stroke-linejoin=\"round\"/>"
            "</svg>").arg(p.repFill, p.repStroke, sw);

    case ToolbarIconId::ReplyAll:
        return QStringLiteral(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 28 28\">"
            "<path d=\"M9.5 7.5L3 13.5l6.5 6\" fill=\"none\" stroke=\"%2\" stroke-width=\"2\" stroke-linecap=\"round\" stroke-linejoin=\"round\"/>"
            "<path d=\"M14.5 6.5L7 13.5l7.5 7v-4.2c4.8 0 8 1.6 10.2 6.2-.8-7-4.5-11.3-10.2-11.3V6.5z\" fill=\"%1\" stroke=\"%2\" stroke-width=\"%3\" stroke-linejoin=\"round\"/>"
            "</svg>").arg(p.repFill, p.repStroke, sw);

    case ToolbarIconId::Forward:
        return QStringLiteral(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 28 28\">"
            "<path d=\"M15.5 6.5L24 13.5l-8.5 7v-4.2c-5.5 0-9 1.6-11.5 6.2.9-7 5-11.3 11.5-11.3V6.5z\" fill=\"%1\" stroke=\"%2\" stroke-width=\"%3\" stroke-linejoin=\"round\"/>"
            "</svg>").arg(p.fwdFill, p.fwdStroke, sw);

    case ToolbarIconId::Archive:
        return QStringLiteral(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 28 28\">"
            "<rect x=\"4\" y=\"6\" width=\"20\" height=\"5\" rx=\"1.2\" fill=\"%1\" stroke=\"%3\" stroke-width=\"%4\"/>"
            "<path d=\"M6 11h16v11.5H6z\" fill=\"%2\" stroke=\"%3\" stroke-width=\"%4\" stroke-linejoin=\"round\"/>"
            "<rect x=\"11\" y=\"14.5\" width=\"6\" height=\"2.4\" rx=\"1\" fill=\"%3\"/>"
            "</svg>").arg(p.arcTop, p.arcFill, p.arcStroke, sw);

    case ToolbarIconId::Flag:
        return QStringLiteral(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 28 28\">"
            "<path d=\"M8 4.5v19.5\" stroke=\"%1\" stroke-width=\"1.8\" stroke-linecap=\"round\"/>"
            "<path d=\"M9 5.5c4.5-1.8 7.5 2.4 13.5 0v9.5c-6 2.4-9-1.8-13.5 0z\" fill=\"%2\" stroke=\"%3\" stroke-width=\"1.3\" stroke-linejoin=\"round\"/>"
            "</svg>").arg(p.pole, p.flagFill, p.flagStroke);

    case ToolbarIconId::Move:
        return QStringLiteral(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 28 28\">"
            "<path d=\"M3.5 8h8l2 2h11v12.5h-21z\" fill=\"%1\" stroke=\"%2\" stroke-width=\"%3\" stroke-linejoin=\"round\"/>"
            "<path d=\"M9.5 16h9m-3-3l3 3-3 3\" fill=\"none\" stroke=\"%4\" stroke-width=\"2\" stroke-linecap=\"round\" stroke-linejoin=\"round\"/>"
            "</svg>").arg(p.moveFill, p.moveStroke, sw, p.moveArrow);

    case ToolbarIconId::Delete:
        return QStringLiteral(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 28 28\">"
            "<path d=\"M7 9h14l-1.3 15H8.3z\" fill=\"%1\" stroke=\"%3\" stroke-width=\"%4\" stroke-linejoin=\"round\"/>"
            "<rect x=\"5\" y=\"6\" width=\"18\" height=\"3\" rx=\"1\" fill=\"%2\" stroke=\"%3\" stroke-width=\"1.3\"/>"
            "<path d=\"M11 12.5v8.5M14 12.5v8.5M17 12.5v8.5\" stroke=\"%3\" stroke-width=\"1.2\" stroke-linecap=\"round\"/>"
            "</svg>").arg(p.delFill, p.delLid, p.delStroke, sw);

    case ToolbarIconId::Mailboxes:
        return QStringLiteral(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 28 28\">"
            "<path d=\"M3 8.5h8l2 2h12v12.5H3z\" fill=\"%1\" stroke=\"%2\" stroke-width=\"%3\" stroke-linejoin=\"round\"/>"
            "<path d=\"M3 13h22\" stroke=\"%2\" stroke-opacity=\"0.35\" stroke-width=\"1.2\"/>"
            "</svg>").arg(p.mbxFill, p.mbxStroke, sw);

    case ToolbarIconId::Find:
        return QStringLiteral(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 28 28\">"
            "<circle cx=\"12.5\" cy=\"12.5\" r=\"7\" fill=\"%1\" stroke=\"%2\" stroke-width=\"2\"/>"
            "<path d=\"M18 18l6 6\" stroke=\"%2\" stroke-width=\"2.6\" stroke-linecap=\"round\"/>"
            "</svg>").arg(p.findFill, p.findStroke);

    case ToolbarIconId::Send:
        return QStringLiteral(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 28 28\">"
            "<path d=\"M3.5 13.5L24 5l-5 19-6.2-6.1-3.5 5v-6.9z\" fill=\"%1\" stroke=\"%2\" stroke-width=\"%3\" stroke-linejoin=\"round\"/>"
            "<path d=\"M24 5L12.8 17.9\" fill=\"none\" stroke=\"%2\" stroke-width=\"1.2\"/>"
            "</svg>").arg(p.sendFill, p.sendStroke, sw);

    case ToolbarIconId::Attach:
        return QStringLiteral(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 28 28\">"
            "<path d=\"M20.5 13.2l-8.2 8.2a4.8 4.8 0 0 1-6.8-6.8l9.1-9.1a3.2 3.2 0 1 1 4.5 4.5l-9.1 9.1a1.6 1.6 0 0 1-2.3-2.3l8.2-8.2\" fill=\"none\" stroke=\"%1\" stroke-width=\"1.9\" stroke-linecap=\"round\" stroke-linejoin=\"round\"/>"
            "</svg>").arg(p.attachStroke);

    case ToolbarIconId::VoiceLips:
        return QStringLiteral(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 28 28\">"
            "<path d=\"M2.5 14c2.8-1.4 5.2-5 8-5.4 1.5-.2 2.6.9 3.5 1.9.9-1 2-2.1 3.5-1.9 2.8.4 5.2 4 8 5.4-3.4.5-6.8 1.2-11.5 1.2S5.9 14.5 2.5 14z\" fill=\"%1\" stroke=\"%2\" stroke-width=\"1.2\" stroke-linejoin=\"round\"/>"
            "<path d=\"M2.5 14c3.4.5 6.8 1.2 11.5 1.2s8.1-.7 11.5-1.2c-2.6 4.4-6.4 6.8-11.5 6.8S5.1 18.4 2.5 14z\" fill=\"%1\" stroke=\"%2\" stroke-width=\"1.2\" stroke-linejoin=\"round\"/>"
            "<path d=\"M3.2 14c3.5.7 7 1.3 10.8 1.3s7.3-.6 10.8-1.3\" fill=\"none\" stroke=\"%2\" stroke-width=\"1.1\" stroke-linecap=\"round\"/>"
            "<path d=\"M9.2 17.6c2.2 1.2 5.4 1.5 8.2.3\" fill=\"none\" stroke=\"%3\" stroke-width=\"1.3\" stroke-linecap=\"round\" stroke-opacity=\"0.85\"/>"
            "</svg>").arg(p.lipsFill, p.lipsStroke, p.lipsHighlight);

    case ToolbarIconId::AddCc:
        return QStringLiteral(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 28 28\">"
            "<circle cx=\"11.5\" cy=\"9.5\" r=\"4\" fill=\"%1\" stroke=\"%2\" stroke-width=\"%3\"/>"
            "<path d=\"M4.2 22.5c0-4 3.3-6.8 7.3-6.8s7.3 2.8 7.3 6.8z\" fill=\"%1\" stroke=\"%2\" stroke-width=\"%3\" stroke-linejoin=\"round\"/>"
            "<path d=\"M21.5 8.5v7M18 12h7\" stroke=\"%4\" stroke-width=\"2.2\" stroke-linecap=\"round\"/>"
            "</svg>").arg(p.personFill, p.personStroke, sw, p.badgeFill);

    case ToolbarIconId::AddBcc:
        return QStringLiteral(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 28 28\">"
            "<circle cx=\"9.5\" cy=\"9.8\" r=\"3.3\" fill=\"%1\" stroke=\"%2\" stroke-width=\"1.3\"/>"
            "<path d=\"M3.5 22c0-3.4 2.6-5.8 6-5.8 1.4 0 2.7.4 3.7 1.1\" fill=\"%1\" stroke=\"%2\" stroke-width=\"1.3\" stroke-linejoin=\"round\"/>"
            "<circle cx=\"15.2\" cy=\"10.8\" r=\"3.1\" fill=\"%1\" stroke=\"%2\" stroke-width=\"1.3\"/>"
            "<path d=\"M9.5 22.5c0-3.2 2.5-5.5 5.7-5.5s5.7 2.3 5.7 5.5z\" fill=\"%1\" stroke=\"%2\" stroke-width=\"1.3\" stroke-linejoin=\"round\"/>"
            "<path d=\"M22.2 6.8v6M19.2 9.8h6\" stroke=\"%3\" stroke-width=\"2\" stroke-linecap=\"round\"/>"
            "</svg>").arg(p.personFill, p.personStroke, p.badgeFill);

    case ToolbarIconId::Contacts:
        return QStringLiteral(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 28 28\">"
            "<rect x=\"5.5\" y=\"4\" width=\"16.5\" height=\"20\" rx=\"2\" fill=\"%1\" stroke=\"%2\" stroke-width=\"%3\"/>"
            "<path d=\"M22 8h2.5v3.2H22zM22 12.6h2.5v3.2H22zM22 17.2h2.5v3.2H22z\" fill=\"%2\" fill-opacity=\"0.35\" stroke=\"%2\" stroke-width=\"1.1\" stroke-linejoin=\"round\"/>"
            "<circle cx=\"13.8\" cy=\"11.2\" r=\"2.7\" fill=\"none\" stroke=\"%2\" stroke-width=\"1.4\"/>"
            "<path d=\"M9.3 18.8c.5-2.6 2.2-4 4.5-4s4 1.4 4.5 4\" fill=\"none\" stroke=\"%2\" stroke-width=\"1.4\" stroke-linecap=\"round\"/>"
            "<path d=\"M4 9h3M4 14h3M4 19h3\" stroke=\"%2\" stroke-width=\"1.6\" stroke-linecap=\"round\"/>"
            "</svg>").arg(p.bookFill, p.bookStroke, sw);

    case ToolbarIconId::Fonts:
        return QStringLiteral(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 28 28\">"
            "<path d=\"M4.8 20.5L9.8 7.5h1.5l5 13M6.9 15.6h7.3\" fill=\"none\" stroke=\"%1\" stroke-width=\"2\" stroke-linecap=\"round\" stroke-linejoin=\"round\"/>"
            "<path d=\"M18.2 13.1c.7-.9 1.7-1.4 2.9-1.4 1.7 0 2.7.9 2.7 2.6v6.2M23.8 16.3h-2.5c-1.8 0-3 .7-3 2.1 0 1.2 1 2.1 2.3 2.1 1.4 0 2.6-.9 3.2-2.1\" fill=\"none\" stroke=\"%1\" stroke-width=\"1.9\" stroke-linecap=\"round\" stroke-linejoin=\"round\"/>"
            "</svg>").arg(p.fontInk);

    case ToolbarIconId::SaveDraft:
        return QStringLiteral(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 28 28\">"
            "<path d=\"M5 5h14.5L23 8.5V22a1.5 1.5 0 0 1-1.5 1.5h-15A1.5 1.5 0 0 1 5 22V5z\" fill=\"%1\" stroke=\"%2\" stroke-width=\"%3\" stroke-linejoin=\"round\"/>"
            "<rect x=\"8.5\" y=\"5\" width=\"9.5\" height=\"6\" rx=\"0.6\" fill=\"#ffffff\" fill-opacity=\"0.8\" stroke=\"%2\" stroke-width=\"1.2\"/>"
            "<rect x=\"14.8\" y=\"6.5\" width=\"1.7\" height=\"3\" rx=\"0.4\" fill=\"%2\"/>"
            "<rect x=\"8\" y=\"14.8\" width=\"12\" height=\"8.7\" rx=\"0.8\" fill=\"#ffffff\" fill-opacity=\"0.85\" stroke=\"%2\" stroke-width=\"1.2\"/>"
            "</svg>").arg(p.saveFill, p.saveStroke, sw);
    }
    return QString();
}

QString ultraToolbarSvg(ToolbarIconId id, bool dark) {
    const QString fg = (id == ToolbarIconId::Compose)
                     ? (dark ? QStringLiteral("#0a84ff") : QStringLiteral("#0071e3"))
                     : (dark ? QStringLiteral("#c8cdd9") : QStringLiteral("#4f5563"));
    switch (id) {
    case ToolbarIconId::GetMail:
        return QStringLiteral(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 20 20\" fill=\"none\" stroke=\"%1\" stroke-width=\"1.6\" stroke-linecap=\"round\" stroke-linejoin=\"round\">"
            "<path d=\"M16.5 10a6.5 6.5 0 1 1-1.9-4.6\"/><path d=\"M16.5 3.5v3.8h-3.8\"/></svg>").arg(fg);
    case ToolbarIconId::Compose:
        return QStringLiteral(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 20 20\" fill=\"none\" stroke=\"%1\" stroke-width=\"1.6\" stroke-linecap=\"round\" stroke-linejoin=\"round\">"
            "<path d=\"M11 3.5H5a2 2 0 0 0-2 2v9.5a2 2 0 0 0 2 2h9.5a2 2 0 0 0 2-2V9\"/>"
            "<path d=\"M15.2 2.8a1.6 1.6 0 0 1 2.2 2.2L10 12.4 7 13.2l.8-3 7.4-7.4z\"/></svg>").arg(fg);
    case ToolbarIconId::Reply:
        return QStringLiteral(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 20 20\" fill=\"none\" stroke=\"%1\" stroke-width=\"1.6\" stroke-linecap=\"round\" stroke-linejoin=\"round\">"
            "<path d=\"M8.5 5.5L4 10l4.5 4.5\"/><path d=\"M4.5 10H12a4.5 4.5 0 0 1 4.5 4.5V16\"/></svg>").arg(fg);
    case ToolbarIconId::ReplyAll:
        return QStringLiteral(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 20 20\" fill=\"none\" stroke=\"%1\" stroke-width=\"1.6\" stroke-linecap=\"round\" stroke-linejoin=\"round\">"
            "<path d=\"M6.5 5.5L2 10l4.5 4.5M10.5 5.5L6 10l4.5 4.5\"/><path d=\"M6.5 10H13a4.5 4.5 0 0 1 4.5 4.5V16\"/></svg>").arg(fg);
    case ToolbarIconId::Forward:
        return QStringLiteral(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 20 20\" fill=\"none\" stroke=\"%1\" stroke-width=\"1.6\" stroke-linecap=\"round\" stroke-linejoin=\"round\">"
            "<path d=\"M11.5 5.5L16 10l-4.5 4.5\"/><path d=\"M15.5 10H8a4.5 4.5 0 0 0-4.5 4.5V16\"/></svg>").arg(fg);
    case ToolbarIconId::Archive:
        return QStringLiteral(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 20 20\" fill=\"none\" stroke=\"%1\" stroke-width=\"1.6\" stroke-linecap=\"round\" stroke-linejoin=\"round\">"
            "<rect x=\"3\" y=\"4\" width=\"14\" height=\"3.5\" rx=\"1\"/>"
            "<path d=\"M4.5 7.5v8a1.5 1.5 0 0 0 1.5 1.5h8a1.5 1.5 0 0 0 1.5-1.5v-8\"/><path d=\"M8.2 11h3.6\"/></svg>").arg(fg);
    case ToolbarIconId::Flag:
        return QStringLiteral(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 20 20\" fill=\"none\" stroke=\"%1\" stroke-width=\"1.6\" stroke-linecap=\"round\" stroke-linejoin=\"round\">"
            "<path d=\"M5 3.5v13\"/><path d=\"M5 4.5h9.5l-2 3.5 2 3.5H5\"/></svg>").arg(fg);
    case ToolbarIconId::Move:
        return QStringLiteral(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 20 20\" fill=\"none\" stroke=\"%1\" stroke-width=\"1.6\" stroke-linecap=\"round\" stroke-linejoin=\"round\">"
            "<path d=\"M3 6a1.5 1.5 0 0 1 1.5-1.5h3.8l1.6 1.7h5.6A1.5 1.5 0 0 1 17 7.7v7.3a1.5 1.5 0 0 1-1.5 1.5h-11A1.5 1.5 0 0 1 3 15V6z\"/></svg>").arg(fg);
    case ToolbarIconId::Delete:
        return QStringLiteral(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 20 20\" fill=\"none\" stroke=\"%1\" stroke-width=\"1.6\" stroke-linecap=\"round\" stroke-linejoin=\"round\">"
            "<path d=\"M4 6h12M8 6V4.2h4V6M6 6l.8 10a1.5 1.5 0 0 0 1.5 1.4h3.4a1.5 1.5 0 0 0 1.5-1.4L14 6\"/></svg>").arg(fg);
    case ToolbarIconId::Mailboxes:
        return QStringLiteral(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 20 20\" fill=\"none\" stroke=\"%1\" stroke-width=\"1.6\" stroke-linecap=\"round\" stroke-linejoin=\"round\">"
            "<rect x=\"2.5\" y=\"3.5\" width=\"15\" height=\"13\" rx=\"2\"/><path d=\"M7.5 3.5v13\"/></svg>").arg(fg);
    case ToolbarIconId::Find:
        return QStringLiteral(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 20 20\" fill=\"none\" stroke=\"%1\" stroke-width=\"1.7\" stroke-linecap=\"round\">"
            "<circle cx=\"9\" cy=\"9\" r=\"5.5\"/><path d=\"M13.2 13.2L17 17\"/></svg>").arg(fg);
    case ToolbarIconId::Send:
        return QStringLiteral(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 20 20\" fill=\"none\" stroke=\"%1\" stroke-width=\"1.6\" stroke-linecap=\"round\" stroke-linejoin=\"round\">"
            "<path d=\"M17 3.5L9.5 11\"/><path d=\"M17 3.5l-5 13.5-2.5-6-6-2.5L17 3.5z\"/></svg>").arg(fg);
    case ToolbarIconId::Attach:
        return QStringLiteral(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 20 20\" fill=\"none\" stroke=\"%1\" stroke-width=\"1.6\" stroke-linecap=\"round\" stroke-linejoin=\"round\">"
            "<path d=\"M14.5 9.5l-5.6 5.6a3.4 3.4 0 1 1-4.8-4.8l6.3-6.3a2.2 2.2 0 1 1 3.1 3.1l-6.3 6.3a1.1 1.1 0 0 1-1.6-1.6l5.6-5.6\"/></svg>").arg(fg);
    case ToolbarIconId::VoiceLips:
        return QStringLiteral(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 20 20\">"
            "<path d=\"M2 10c2-1 3.7-3.6 5.7-3.9 1.1-.1 1.8.6 2.3 1.4.5-.8 1.2-1.5 2.3-1.4 2 .3 3.7 2.9 5.7 3.9-2.4.4-4.8.9-8 .9s-5.6-.5-8-.9z\" fill=\"#e2434b\" stroke=\"#8e1c24\" stroke-width=\"0.9\" stroke-linejoin=\"round\"/>"
            "<path d=\"M2 10c2.4.4 4.8.9 8 .9s5.6-.5 8-.9c-1.8 3.2-4.6 4.9-8 4.9S3.8 13.2 2 10z\" fill=\"#e2434b\" stroke=\"#8e1c24\" stroke-width=\"0.9\" stroke-linejoin=\"round\"/>"
            "<path d=\"M6.8 12.6c1.6.9 3.8 1 5.8.2\" fill=\"none\" stroke=\"#ff9ea4\" stroke-width=\"1\" stroke-linecap=\"round\"/></svg>");
    case ToolbarIconId::AddCc:
        return QStringLiteral(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 20 20\" fill=\"none\" stroke=\"%1\" stroke-width=\"1.6\" stroke-linecap=\"round\" stroke-linejoin=\"round\">"
            "<circle cx=\"8\" cy=\"7\" r=\"2.8\"/><path d=\"M3 16c0-2.7 2.2-4.5 5-4.5s5 1.8 5 4.5\"/><path d=\"M15.5 6.5v5M13 9h5\"/></svg>").arg(fg);
    case ToolbarIconId::AddBcc:
        return QStringLiteral(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 20 20\" fill=\"none\" stroke=\"%1\" stroke-width=\"1.5\" stroke-linecap=\"round\" stroke-linejoin=\"round\">"
            "<circle cx=\"6.8\" cy=\"7.2\" r=\"2.3\"/><path d=\"M2.5 15.8c0-2.3 1.9-3.9 4.3-3.9\"/><circle cx=\"11\" cy=\"8\" r=\"2.2\"/><path d=\"M7 16c0-2.2 1.8-3.7 4-3.7s4 1.5 4 3.7\"/><path d=\"M16 5.2v4.2M13.9 7.3h4.2\"/></svg>").arg(fg);
    case ToolbarIconId::Contacts:
        return QStringLiteral(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 20 20\" fill=\"none\" stroke=\"%1\" stroke-width=\"1.5\" stroke-linecap=\"round\" stroke-linejoin=\"round\">"
            "<rect x=\"4\" y=\"3\" width=\"11.5\" height=\"14\" rx=\"1.5\"/><circle cx=\"9.8\" cy=\"8\" r=\"1.9\"/><path d=\"M6.6 13.4c.4-1.8 1.6-2.7 3.2-2.7s2.8.9 3.2 2.7\"/><path d=\"M15.5 6.5h1.8M15.5 10h1.8M15.5 13.5h1.8\"/></svg>").arg(fg);
    case ToolbarIconId::Fonts:
        return QStringLiteral(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 20 20\" fill=\"none\" stroke=\"%1\" stroke-width=\"1.6\" stroke-linecap=\"round\" stroke-linejoin=\"round\">"
            "<path d=\"M3.2 14.8L6.8 5.4h1.1l3.6 9.4M4.8 11.4h5.1\"/><path d=\"M13 9.4c.5-.6 1.2-1 2.1-1 1.2 0 1.9.6 1.9 1.9v4.5M17 11.7h-1.8c-1.3 0-2.1.5-2.1 1.5 0 .9.7 1.5 1.6 1.5 1 0 1.9-.6 2.3-1.5\"/></svg>").arg(fg);
    case ToolbarIconId::SaveDraft:
        return QStringLiteral(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 20 20\" fill=\"none\" stroke=\"%1\" stroke-width=\"1.5\" stroke-linecap=\"round\" stroke-linejoin=\"round\">"
            "<path d=\"M3.8 3.5h10l2.7 2.7v9.3a1 1 0 0 1-1 1H3.8a1 1 0 0 1-1-1v-11a1 1 0 0 1 1-1z\"/><path d=\"M6.5 3.5v4.2h6.5V3.5M6 16.5v-5.5h8v5.5\"/></svg>").arg(fg);
    }
    return QString();
}

uint32_t fnv1a32(const QString &name) {
    const QByteArray bytes = name.toLower().toUtf8();
    uint32_t hash = 2166136261u;
    for (unsigned char b : bytes) {
        hash ^= b;
        hash *= 16777619u;
    }
    return hash;
}

struct FolderPair {
    const char *fill;
    const char *stroke;
};

constexpr FolderPair kCustomFolderPalette[] = {
    { "#f199b8", "#9e345a" }, // rose
    { "#7fd3f0", "#146c8c" }, // sky
    { "#b79af0", "#5e3a9e" }, // violet
    { "#9fa8f5", "#3a449e" }, // indigo
    { "#66cfd1", "#146c6e" }, // teal
    { "#e79bf2", "#8a2a9b" }, // orchid
    { "#7fe3c0", "#147a5a" }, // mint
    { "#f4b97c", "#9c5c19" }, // amber
};

constexpr const char *kUltraCustomColors[] = {
    "#db2777", "#0891b2", "#7c3aed", "#4f46e5",
    "#0d9488", "#6366f1", "#0284c7", "#d97706"
};

QString mixHex(const QString &hexA, const QString &hexB, qreal t) {
    const QColor a(hexA);
    const QColor b(hexB);
    if (!a.isValid() || !b.isValid()) return hexA;
    const int r = qBound(0, qRound(a.red() + (b.red() - a.red()) * t), 255);
    const int g = qBound(0, qRound(a.green() + (b.green() - a.green()) * t), 255);
    const int bl = qBound(0, qRound(a.blue() + (b.blue() - a.blue()) * t), 255);
    return QColor(r, g, bl).name(QColor::HexRgb);
}

QString liftHex(const QString &hex, bool dark, qreal amount = 0.16) {
    return dark ? mixHex(hex, QStringLiteral("#ffffff"), amount) : hex;
}

struct HeritageFolderTones {
    QString top;
    QString bottom;
    QString tab;
    QString stroke;
};

HeritageFolderTones heritageTonesForHex(const QString &customHex) {
    const QString h = customHex.trimmed().toLower();
    if (h.isEmpty() || h == QLatin1String("#7bb3eb")) {
        return { QStringLiteral("#d4e8fc"), QStringLiteral("#7bb3eb"), QStringLiteral("#a6cff5"), QStringLiteral("#4273ad") };
    }
    if (h == QLatin1String("#e0be72")) {
        return { QStringLiteral("#fdf2d2"), QStringLiteral("#e0be72"), QStringLiteral("#ebd08f"), QStringLiteral("#947432") };
    }
    if (h == QLatin1String("#8ec282")) {
        return { QStringLiteral("#daf0d5"), QStringLiteral("#8ec282"), QStringLiteral("#b3d9aa"), QStringLiteral("#47753d") };
    }
    if (h == QLatin1String("#6cc2bd")) {
        return { QStringLiteral("#cfeef0"), QStringLiteral("#6cc2bd"), QStringLiteral("#9bd9d5"), QStringLiteral("#2e7874") };
    }
    if (h == QLatin1String("#df92a8")) {
        return { QStringLiteral("#f7dce4"), QStringLiteral("#df92a8"), QStringLiteral("#ebb8c7"), QStringLiteral("#8f455b") };
    }
    if (h == QLatin1String("#9d98db")) {
        return { QStringLiteral("#e2e0f7"), QStringLiteral("#9d98db"), QStringLiteral("#c0bce8"), QStringLiteral("#555091") };
    }
    if (h == QLatin1String("#e6a85c")) {
        return { QStringLiteral("#fce8cc"), QStringLiteral("#e6a85c"), QStringLiteral("#f2c68f"), QStringLiteral("#945a1a") };
    }
    if (h == QLatin1String("#98a2b0")) {
        return { QStringLiteral("#dfe3ea"), QStringLiteral("#98a2b0"), QStringLiteral("#bcc3ce"), QStringLiteral("#545d6b") };
    }
    return {
        mixHex(h, QStringLiteral("#ffffff"), 0.52),
        h,
        mixHex(h, QStringLiteral("#ffffff"), 0.28),
        mixHex(h, QStringLiteral("#1a1a1f"), 0.42)
    };
}

QString heritageFolderSvg(FolderIconId id, bool dark, const QString &customColorHex) {
    auto L = [dark](const char *hex, qreal amt = 0.16) {
        return liftHex(QLatin1String(hex), dark, amt);
    };
    switch (id) {
    case FolderIconId::Inbox:
        return QStringLiteral(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 32 32\">"
            "<rect x=\"4\" y=\"5\" width=\"24\" height=\"22\" rx=\"2.2\" fill=\"%1\" stroke=\"%2\" stroke-width=\"1.3\"/>"
            "<rect x=\"6.5\" y=\"7.5\" width=\"19\" height=\"10\" rx=\"1\" fill=\"%3\"/>"
            "<rect x=\"8.5\" y=\"9\" width=\"15\" height=\"3\" rx=\"0.6\" fill=\"#ffffff\" stroke=\"%4\" stroke-width=\"0.6\"/>"
            "<rect x=\"8.5\" y=\"13\" width=\"15\" height=\"3.5\" rx=\"0.6\" fill=\"#ffffff\" stroke=\"%4\" stroke-width=\"0.6\"/>"
            "<path d=\"M4 18h7l2 2.8h6l2-2.8h7v7a2 2 0 0 1-2 2H6a2 2 0 0 1-2-2z\" fill=\"%5\" stroke=\"%2\" stroke-width=\"1.2\" stroke-linejoin=\"round\"/></svg>")
            .arg(L("#cfa14c", 0.14), L("#7a5718", 0.24), L("#8c6620", 0.14), L("#b59b65", 0.20), L("#e6c273", 0.12));
    case FolderIconId::Drafts:
        return QStringLiteral(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 32 32\">"
            "<defs><linearGradient id=\"pd\" x1=\"0\" y1=\"0\" x2=\"0\" y2=\"1\">"
            "<stop offset=\"0%\" stop-color=\"%1\"/><stop offset=\"100%\" stop-color=\"%2\"/></linearGradient></defs>"
            "<path d=\"M7 4h12l6 6v18H7z\" fill=\"url(#pd)\" stroke=\"%3\" stroke-width=\"1.2\" stroke-linejoin=\"round\"/>"
            "<path d=\"M19 4v6h6\" fill=\"%4\" stroke=\"%3\" stroke-width=\"1.1\" stroke-linejoin=\"round\"/>"
            "<path d=\"M10.5 14h11M10.5 18h11M10.5 22h7\" stroke=\"%5\" stroke-width=\"1.2\" stroke-linecap=\"round\"/></svg>")
            .arg(L("#ffffff", 0.08), L("#e6e8ec", 0.14), L("#7c8490", 0.25), L("#d3d7de", 0.15), L("#98a0ad", 0.20));
    case FolderIconId::Sent:
        return QStringLiteral(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 32 32\">"
            "<path d=\"M3 14.5 29 5 21.5 27 15 19.5z\" fill=\"%1\" stroke=\"%2\" stroke-width=\"1.25\" stroke-linejoin=\"round\"/>"
            "<path d=\"M15 19.5 29 5 11.5 17.5z\" fill=\"%3\"/>"
            "<path d=\"M11.5 17.5 15 19.5 12.8 25z\" fill=\"%4\" stroke=\"%2\" stroke-width=\"1\" stroke-linejoin=\"round\"/>"
            "<path d=\"M15 19.5 29 5\" stroke=\"%2\" stroke-width=\"1.1\"/></svg>")
            .arg(L("#ffffff", 0.08), L("#626b78", 0.25), L("#cfd5de", 0.14), L("#9aa3b0", 0.15));
    case FolderIconId::Archive:
        return QStringLiteral(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 32 32\">"
            "<rect x=\"6\" y=\"13\" width=\"20\" height=\"14\" rx=\"1.5\" fill=\"%1\" stroke=\"%2\" stroke-width=\"1.2\"/>"
            "<rect x=\"4\" y=\"6.5\" width=\"24\" height=\"6.8\" rx=\"1.5\" fill=\"%3\" stroke=\"%2\" stroke-width=\"1.2\"/>"
            "<rect x=\"12\" y=\"16.5\" width=\"8\" height=\"3\" rx=\"1\" fill=\"%4\" stroke=\"%2\" stroke-width=\"1\"/></svg>")
            .arg(L("#cfa96b", 0.14), L("#7d5c28", 0.24), L("#ebd7b2", 0.12), L("#ffffff", 0.10));
    case FolderIconId::Junk:
        return QStringLiteral(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 32 32\">"
            "<path d=\"M9 6h14l2 4v16.5a1.5 1.5 0 0 1-1.5 1.5h-15A1.5 1.5 0 0 1 7 26.5V10z\" fill=\"%1\" stroke=\"%2\" stroke-width=\"1.2\" stroke-linejoin=\"round\"/>"
            "<path d=\"M9 6h14l-1.5 4h-11z\" fill=\"%3\" stroke=\"%2\" stroke-width=\"1.1\" stroke-linejoin=\"round\"/>"
            "<path d=\"M16 14v5.5M16 22.8v.4\" stroke=\"%2\" stroke-width=\"2.3\" stroke-linecap=\"round\"/></svg>")
            .arg(L("#d69c4f", 0.14), L("#824f16", 0.24), L("#f0c88a", 0.12));
    case FolderIconId::Trash:
        return QStringLiteral(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 32 32\">"
            "<defs><linearGradient id=\"tr\" x1=\"0\" y1=\"0\" x2=\"1\" y2=\"0\">"
            "<stop offset=\"0%\" stop-color=\"%1\"/><stop offset=\"45%\" stop-color=\"%2\"/><stop offset=\"100%\" stop-color=\"%3\"/></linearGradient></defs>"
            "<path d=\"M7.5 10h17l-2.2 17a1.5 1.5 0 0 1-1.5 1.3h-9.6a1.5 1.5 0 0 1-1.5-1.3z\" fill=\"url(#tr)\" stroke=\"%4\" stroke-width=\"1.2\"/>"
            "<path d=\"M12.2 12.5l.8 13M16 12.5v13M19.8 12.5l-.8 13M8.8 16.5h14.4M9.4 21.5h13.2\" stroke=\"%4\" stroke-opacity=\"0.55\" stroke-width=\"1\"/>"
            "<ellipse cx=\"16\" cy=\"9.5\" rx=\"9.5\" ry=\"2.6\" fill=\"%2\" stroke=\"%4\" stroke-width=\"1.2\"/>"
            "<ellipse cx=\"16\" cy=\"9.5\" rx=\"6.2\" ry=\"1.2\" fill=\"%3\"/></svg>")
            .arg(L("#b6bec9", 0.14), L("#e2e6ec", 0.10), L("#8e96a3", 0.14), L("#59616d", 0.24));
    case FolderIconId::Custom: {
        const HeritageFolderTones t = heritageTonesForHex(customColorHex);
        return QStringLiteral(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 32 32\">"
            "<defs><linearGradient id=\"gf\" x1=\"0\" y1=\"0\" x2=\"0\" y2=\"1\">"
            "<stop offset=\"0%\" stop-color=\"%1\"/><stop offset=\"100%\" stop-color=\"%2\"/></linearGradient></defs>"
            "<path d=\"M3 9a2 2 0 0 1 2-2h7l2 3h13a2 2 0 0 1 2 2v13a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z\" fill=\"%3\" stroke=\"%4\" stroke-width=\"1.2\" stroke-linejoin=\"round\"/>"
            "<path d=\"M3 12.5h26v12.5a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z\" fill=\"url(#gf)\" stroke=\"%4\" stroke-width=\"1.2\" stroke-linejoin=\"round\"/>"
            "<path d=\"M4.2 13.7h23.6\" stroke=\"#ffffff\" stroke-opacity=\"%5\" stroke-width=\"1\"/></svg>")
            .arg(liftHex(t.top, dark, 0.12),
                 liftHex(t.bottom, dark, 0.12),
                 liftHex(t.tab, dark, 0.14),
                 liftHex(t.stroke, dark, 0.22),
                 dark ? QStringLiteral("0.25") : QStringLiteral("0.65"));
    }
    }
    return QString();
}

QString standardFolderSvg(FolderIconId id, const QString &customName, const QString &customColorHex) {
    switch (id) {
    case FolderIconId::Inbox:
        return QStringLiteral(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 16 16\">"
            "<path d=\"M1.5 8.5h3.8l1.2 2h3l1.2-2h3.8v5.5h-13z\" fill=\"#4f83cf\" stroke=\"#28508e\" stroke-width=\"1.1\"/>"
            "<path d=\"M8 2v5.2M5.7 5L8 7.3 10.3 5\" fill=\"none\" stroke=\"#28508e\" stroke-width=\"1.4\" stroke-linecap=\"round\"/></svg>");
    case FolderIconId::Drafts:
        return QStringLiteral(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 16 16\">"
            "<rect x=\"2.5\" y=\"1.5\" width=\"11\" height=\"13\" rx=\"1\" fill=\"#fff3c4\" stroke=\"#9a8332\" stroke-width=\"1.1\"/>"
            "<path d=\"M5 5.5h6M5 8.5h6M5 11.5h4\" stroke=\"#9a8332\" stroke-width=\"1.1\"/></svg>");
    case FolderIconId::Sent:
        return QStringLiteral(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 16 16\">"
            "<path d=\"M1.5 8l13-5.5-3 11.5-3.8-3.6-2 3.1V8.8z\" fill=\"#49ad5d\" stroke=\"#216332\" stroke-width=\"1.1\" stroke-linejoin=\"round\"/></svg>");
    case FolderIconId::Archive:
        return QStringLiteral(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 16 16\">"
            "<rect x=\"1.5\" y=\"2.5\" width=\"13\" height=\"3.5\" rx=\"0.8\" fill=\"#c79a63\" stroke=\"#754f22\" stroke-width=\"1.1\"/>"
            "<rect x=\"2.5\" y=\"6\" width=\"11\" height=\"7.5\" fill=\"#d9b07d\" stroke=\"#754f22\" stroke-width=\"1.1\"/></svg>");
    case FolderIconId::Junk:
        return QStringLiteral(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 16 16\">"
            "<path d=\"M8 2l6.2 11.5H1.8z\" fill=\"#f3a154\" stroke=\"#9c5012\" stroke-width=\"1.1\" stroke-linejoin=\"round\"/>"
            "<path d=\"M8 6.5v3.2M8 11.5v.6\" stroke=\"#7c3a09\" stroke-width=\"1.4\" stroke-linecap=\"round\"/></svg>");
    case FolderIconId::Trash:
        return QStringLiteral(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 16 16\">"
            "<path d=\"M4 4.5h8l-.9 9.5H4.9z\" fill=\"#c7cdd6\" stroke=\"#57606e\" stroke-width=\"1.1\"/>"
            "<rect x=\"2.5\" y=\"2.5\" width=\"11\" height=\"2\" rx=\"0.5\" fill=\"#9ea7b5\" stroke=\"#57606e\" stroke-width=\"1.1\"/></svg>");
    case FolderIconId::Custom: {
        QString fillCol;
        QString strokeCol;
        if (!customColorHex.isEmpty() && QColor(customColorHex).isValid()) {
            fillCol = mixHex(customColorHex, QStringLiteral("#ffffff"), 0.14);
            strokeCol = mixHex(customColorHex, QStringLiteral("#1a1a1f"), 0.42);
        } else {
            const size_t idx = fnv1a32(customName) % (sizeof(kCustomFolderPalette) / sizeof(kCustomFolderPalette[0]));
            const FolderPair &pair = kCustomFolderPalette[idx];
            fillCol = QLatin1String(pair.fill);
            strokeCol = QLatin1String(pair.stroke);
        }
        return QStringLiteral(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 16 16\">"
            "<path d=\"M1.5 3.5h4.8l1.4 1.5h6.8v8.5h-13z\" fill=\"%1\" stroke=\"%2\" stroke-width=\"1.1\" stroke-linejoin=\"round\"/></svg>")
            .arg(fillCol, strokeCol);
    }
    }
    return QString();
}

QString ultraFolderSvg(FolderIconId id, bool dark, const QString &customName, const QString &customColorHex) {
    switch (id) {
    case FolderIconId::Inbox: {
        const QString col = dark ? QStringLiteral("#0a84ff") : QStringLiteral("#0071e3");
        return QStringLiteral(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 20 20\" fill=\"none\" stroke=\"%1\" stroke-width=\"1.6\" stroke-linecap=\"round\" stroke-linejoin=\"round\">"
            "<path d=\"M3 11.5h4l1.5 2.2h3L13 11.5h4\"/><rect x=\"3\" y=\"4\" width=\"14\" height=\"12\" rx=\"2\"/></svg>").arg(col);
    }
    case FolderIconId::Drafts:
        return QStringLiteral(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 20 20\" fill=\"none\" stroke=\"#d97706\" stroke-width=\"1.6\" stroke-linecap=\"round\" stroke-linejoin=\"round\">"
            "<path d=\"M5 3.5h7l3 3v10a1 1 0 0 1-1 1H5a1 1 0 0 1-1-1v-12a1 1 0 0 1 1-1z\"/><path d=\"M7.5 10h5M7.5 13h3.5\"/></svg>");
    case FolderIconId::Sent:
        return QStringLiteral(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 20 20\" fill=\"none\" stroke=\"#16a34a\" stroke-width=\"1.6\" stroke-linecap=\"round\" stroke-linejoin=\"round\">"
            "<path d=\"M17 3.5L9.5 11\"/><path d=\"M17 3.5l-5 13.5-2.5-6-6-2.5L17 3.5z\"/></svg>");
    case FolderIconId::Archive:
        return QStringLiteral(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 20 20\" fill=\"none\" stroke=\"#b45309\" stroke-width=\"1.6\" stroke-linecap=\"round\" stroke-linejoin=\"round\">"
            "<rect x=\"3\" y=\"4\" width=\"14\" height=\"3.5\" rx=\"1\"/>"
            "<path d=\"M4.5 7.5v8a1.5 1.5 0 0 0 1.5 1.5h8a1.5 1.5 0 0 0 1.5-1.5v-8\"/><path d=\"M8.2 11h3.6\"/></svg>");
    case FolderIconId::Junk:
        return QStringLiteral(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 20 20\" fill=\"none\" stroke=\"#ea580c\" stroke-width=\"1.6\" stroke-linecap=\"round\" stroke-linejoin=\"round\">"
            "<path d=\"M10 3.5l6.5 11.5a1 1 0 0 1-.9 1.5H4.4a1 1 0 0 1-.9-1.5L10 3.5z\"/><path d=\"M10 8v3.5M10 14h.01\"/></svg>");
    case FolderIconId::Trash:
        return QStringLiteral(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 20 20\" fill=\"none\" stroke=\"#e11d48\" stroke-width=\"1.6\" stroke-linecap=\"round\" stroke-linejoin=\"round\">"
            "<path d=\"M4 6h12M8 6V4.2h4V6M6 6l.8 10a1.5 1.5 0 0 0 1.5 1.4h3.4a1.5 1.5 0 0 0 1.5-1.4L14 6\"/></svg>");
    case FolderIconId::Custom: {
        QString col;
        if (!customColorHex.isEmpty() && QColor(customColorHex).isValid()) {
            col = customColorHex;
        } else {
            const size_t idx = fnv1a32(customName) % (sizeof(kUltraCustomColors) / sizeof(kUltraCustomColors[0]));
            col = QLatin1String(kUltraCustomColors[idx]);
        }
        return QStringLiteral(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 20 20\" fill=\"none\" stroke=\"%1\" stroke-width=\"1.6\" stroke-linecap=\"round\" stroke-linejoin=\"round\">"
            "<path d=\"M3 6.2A1.5 1.5 0 0 1 4.5 4.7h3.6l1.5 1.6h5.9A1.5 1.5 0 0 1 17 7.8v6.7A1.5 1.5 0 0 1 15.5 16h-11A1.5 1.5 0 0 1 3 14.5V6.2z\"/></svg>")
            .arg(col);
    }
    }
    return QString();
}

qreal effectiveDpr(qreal requested) {
    if (requested > 0.0) {
        return requested;
    }
    if (auto *screen = QGuiApplication::primaryScreen()) {
        return screen->devicePixelRatio();
    }
    return 1.0;
}

QPixmap renderSvgCached(const QString &cacheKey, const QString &svg, int logicalSize, qreal dpr) {
    const qreal scale = effectiveDpr(dpr);
    const QString fullKey = QStringLiteral("%1@%2:%3").arg(cacheKey).arg(logicalSize).arg(scale, 0, 'f', 2);

    {
        QMutexLocker lock(&g_cacheMutex);
        auto it = g_pixmapCache.constFind(fullKey);
        if (it != g_pixmapCache.constEnd()) {
            return it.value();
        }
    }

    const int px = qMax(1, qRound(logicalSize * scale));
    QPixmap pm(px, px);
    pm.fill(Qt::transparent);
    pm.setDevicePixelRatio(scale);

    QSvgRenderer renderer(svg.toUtf8());
    QPainter p(&pm);
    p.setRenderHint(QPainter::Antialiasing, true);
    p.setRenderHint(QPainter::SmoothPixmapTransform, true);
    renderer.render(&p, QRectF(0, 0, logicalSize, logicalSize));
    p.end();

    QMutexLocker lock(&g_cacheMutex);
    g_pixmapCache.insert(fullKey, pm);
    return pm;
}

QString postalToolbarSvg(ToolbarIconId id, bool muted, bool dark) {
    auto L = [dark](const char *hex, qreal amt = 0.14) {
        return liftHex(QLatin1String(hex), dark, amt);
    };
    auto envArrow = [&](const char *fill, const char *stroke, bool right, bool dbl) {
        auto arrowPath = [&](int dx, int dy) {
            if (right) {
                return QStringLiteral(
                    "<path d=\"M%1 %2c0-4 3-6 7.5-6h1.5V5l5.5 4.8-5.5 4.8v-3h-1.8c-2.5 0-4.2 1.2-5 3.6z\" "
                    "fill=\"%3\" stroke=\"%4\" stroke-width=\"1.1\" stroke-linejoin=\"round\"/>")
                    .arg(13 + dx).arg(14 + dy).arg(L(fill, 0.14), L(stroke, 0.24));
            }
            return QStringLiteral(
                "<path d=\"M%1 %2c0-4-3-6-7.5-6H10V5L4.5 9.8 10 14.6v-3h1.8c2.5 0 4.2 1.2 5 3.6z\" "
                "fill=\"%3\" stroke=\"%4\" stroke-width=\"1.1\" stroke-linejoin=\"round\"/>")
                .arg(19 + dx).arg(14 + dy).arg(L(fill, 0.14), L(stroke, 0.24));
        };
        const QString arrows = dbl ? (arrowPath(5, -1) + arrowPath(-1, 1)) : arrowPath(0, 0);
        return QStringLiteral(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 32 32\">"
            "<rect x=\"4\" y=\"13\" width=\"24\" height=\"14.5\" rx=\"1.5\" fill=\"#ffffff\" stroke=\"%1\" stroke-width=\"1.2\"/>"
            "<path d=\"M4.5 13.8L16 22l11.5-8.2\" fill=\"none\" stroke=\"%2\" stroke-width=\"1.1\"/>%3</svg>")
            .arg(L("#7a8494", 0.24), L("#98a2b2", 0.20), arrows);
    };

    switch (id) {
    case ToolbarIconId::GetMail:
        return QStringLiteral(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 32 32\">"
            "<defs><linearGradient id=\"cb\" x1=\"0\" y1=\"0\" x2=\"0\" y2=\"1\">"
            "<stop offset=\"0%\" stop-color=\"%1\"/><stop offset=\"100%\" stop-color=\"%2\"/></linearGradient></defs>"
            "<rect x=\"4\" y=\"6\" width=\"24\" height=\"21\" rx=\"2\" fill=\"url(#cb)\" stroke=\"%3\" stroke-width=\"1.2\"/>"
            "<rect x=\"6.5\" y=\"8\" width=\"19\" height=\"10\" rx=\"1\" fill=\"%4\"/>"
            "<rect x=\"8.5\" y=\"7\" width=\"15\" height=\"9\" rx=\"0.8\" fill=\"#ffffff\" stroke=\"%5\" stroke-width=\"0.9\"/>"
            "<rect x=\"19.5\" y=\"8.5\" width=\"2.5\" height=\"2.2\" fill=\"%6\"/>"
            "<path d=\"M4 18h7l2 3h6l2-3h7v7a2 2 0 0 1-2 2H6a2 2 0 0 1-2-2z\" fill=\"url(#cb)\" stroke=\"%3\" stroke-width=\"1.2\" stroke-linejoin=\"round\"/>"
            "<path d=\"M16 11v7.5M12.2 15.5L16 19.5l3.8-4\" fill=\"none\" stroke=\"%7\" stroke-width=\"4\" stroke-linecap=\"round\" stroke-linejoin=\"round\"/>"
            "<path d=\"M16 11v7.5M12.2 15.5L16 19.5l3.8-4\" fill=\"none\" stroke=\"%8\" stroke-width=\"2.3\" stroke-linecap=\"round\" stroke-linejoin=\"round\"/></svg>")
            .arg(L(muted ? "#e0cca0" : "#ebd088", 0.12),
                 L(muted ? "#bf9f63" : "#cfa14c", 0.12),
                 L(muted ? "#6e572b" : "#7a5718", 0.22),
                 L("#8a621c", 0.14),
                 L("#a8b0bc", 0.18),
                 L("#628cd4", 0.14),
                 L(muted ? "#2d4770" : "#1f4485", 0.22),
                 L(muted ? "#5478ad" : "#4273c4", 0.16));
    case ToolbarIconId::Compose:
        return QStringLiteral(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 32 32\">"
            "<rect x=\"5\" y=\"5\" width=\"19\" height=\"23\" rx=\"1.4\" fill=\"#ffffff\" stroke=\"%1\" stroke-width=\"1.2\"/>"
            "<path d=\"M8.5 11h9M8.5 15h8M8.5 19h6\" stroke=\"%2\" stroke-width=\"1.1\" stroke-linecap=\"round\"/>"
            "<g transform=\"translate(2,1)\">"
            "<path d=\"M13 24l1.2-4.2L23.5 8.5l3.2 3.2L17.4 23z\" fill=\"%3\" stroke=\"%4\" stroke-width=\"1.1\" stroke-linejoin=\"round\"/>"
            "<path d=\"M23.5 8.5l1.7-1.7a1.5 1.5 0 0 1 2.1 0l1.1 1.1a1.5 1.5 0 0 1 0 2.1l-1.7 1.7z\" fill=\"%5\" stroke=\"%6\" stroke-width=\"1\"/>"
            "<path d=\"M13 24l1.2-4.2 3.2 3.2z\" fill=\"%7\" stroke=\"%4\" stroke-width=\"0.9\"/>"
            "<path d=\"M13 24l1.5-1.1-.4-1.4z\" fill=\"#2c2c30\"/></g></svg>")
            .arg(L("#7c8490", 0.24),
                 L("#c2c8d1", 0.18),
                 L(muted ? "#e3c168" : "#f5c94c", 0.12),
                 L(muted ? "#806420" : "#8f6914", 0.24),
                 L("#e88b8b", 0.12),
                 L("#8c3b3b", 0.24),
                 L("#f0d8b0", 0.10));
    case ToolbarIconId::Reply:
        return envArrow(muted ? "#5779a6" : "#4474c4", muted ? "#2e4769" : "#1e4382", false, false);
    case ToolbarIconId::ReplyAll:
        return envArrow(muted ? "#5779a6" : "#4474c4", muted ? "#2e4769" : "#1e4382", false, true);
    case ToolbarIconId::Forward:
        return envArrow(muted ? "#639673" : "#4ea365", muted ? "#31593e" : "#216334", true, false);
    case ToolbarIconId::Archive:
        return QStringLiteral(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 32 32\">"
            "<rect x=\"6\" y=\"13\" width=\"20\" height=\"14\" rx=\"1.5\" fill=\"%1\" stroke=\"%2\" stroke-width=\"1.2\"/>"
            "<rect x=\"4\" y=\"6.5\" width=\"24\" height=\"6.8\" rx=\"1.5\" fill=\"%3\" stroke=\"%2\" stroke-width=\"1.2\"/>"
            "<rect x=\"12\" y=\"16.5\" width=\"8\" height=\"3\" rx=\"1\" fill=\"#ffffff\" stroke=\"%2\" stroke-width=\"1\"/></svg>")
            .arg(L(muted ? "#bfa682" : "#cfa96b", 0.14),
                 L(muted ? "#6b573b" : "#7d5c28", 0.24),
                 L(muted ? "#dfd0b8" : "#ebd7b2", 0.12));
    case ToolbarIconId::Flag:
        return QStringLiteral(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 32 32\">"
            "<path d=\"M9 5h16l-4 5.5 4 5.5H9z\" fill=\"%1\" stroke=\"%2\" stroke-width=\"1.2\" stroke-linejoin=\"round\"/>"
            "<path d=\"M9 4v24\" stroke=\"%3\" stroke-width=\"2\" stroke-linecap=\"round\"/></svg>")
            .arg(L(muted ? "#c75d52" : "#e05a3a", 0.14),
                 L(muted ? "#752b23" : "#8c2a14", 0.24),
                 L("#4e5866", 0.24));
    case ToolbarIconId::Move:
        return QStringLiteral(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 32 32\">"
            "<defs><linearGradient id=\"mv\" x1=\"0\" y1=\"0\" x2=\"0\" y2=\"1\">"
            "<stop offset=\"0%\" stop-color=\"%1\"/><stop offset=\"100%\" stop-color=\"%2\"/></linearGradient></defs>"
            "<path d=\"M3 9a2 2 0 0 1 2-2h7l2 3h13a2 2 0 0 1 2 2v13a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z\" fill=\"url(#mv)\" stroke=\"%3\" stroke-width=\"1.2\" stroke-linejoin=\"round\"/>"
            "<path d=\"M10 18h8.5v-3l4.5 4.2-4.5 4.2v-3H10z\" fill=\"#ffffff\" stroke=\"%3\" stroke-width=\"1\" stroke-linejoin=\"round\"/></svg>")
            .arg(L(muted ? "#c9d8e8" : "#d4e8fc", 0.12),
                 L(muted ? "#8ba6c4" : "#7bb3eb", 0.12),
                 L(muted ? "#4d6785" : "#4273ad", 0.24));
    case ToolbarIconId::Delete:
        if (muted) {
            return heritageFolderSvg(FolderIconId::Trash, dark, QString());
        }
        return QStringLiteral(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 32 32\">"
            "<defs><linearGradient id=\"no\" x1=\"0\" y1=\"0\" x2=\"0\" y2=\"1\">"
            "<stop offset=\"0%\" stop-color=\"%1\"/><stop offset=\"100%\" stop-color=\"%2\"/></linearGradient></defs>"
            "<circle cx=\"16\" cy=\"16\" r=\"11.5\" fill=\"none\" stroke=\"url(#no)\" stroke-width=\"4.2\"/>"
            "<circle cx=\"16\" cy=\"16\" r=\"13.2\" fill=\"none\" stroke=\"%3\" stroke-width=\"0.9\"/>"
            "<circle cx=\"16\" cy=\"16\" r=\"9.4\" fill=\"none\" stroke=\"%3\" stroke-width=\"0.8\"/>"
            "<path d=\"M9 9L23 23\" stroke=\"url(#no)\" stroke-width=\"4\" stroke-linecap=\"round\"/>"
            "<path d=\"M10 8.5L23.5 22\" stroke=\"#ffffff\" stroke-opacity=\"0.35\" stroke-width=\"1\"/></svg>")
            .arg(L("#ff5959", 0.08), L("#c4161c", 0.12), L("#7a0d11", 0.22));
    case ToolbarIconId::Mailboxes:
        return QStringLiteral(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 32 32\">"
            "<defs><linearGradient id=\"mb\" x1=\"0\" y1=\"0\" x2=\"1\" y2=\"0\">"
            "<stop offset=\"0%\" stop-color=\"%1\"/><stop offset=\"100%\" stop-color=\"%2\"/></linearGradient></defs>"
            "<path d=\"M8.5 15V7.5h3v3H9.8v4.5z\" fill=\"%3\" stroke=\"%4\" stroke-width=\"0.8\" stroke-linejoin=\"round\"/>"
            "<path d=\"M10 27V13a6.5 6.5 0 0 1 13 0v14z\" fill=\"url(#mb)\" stroke=\"%5\" stroke-width=\"1.2\" stroke-linejoin=\"round\"/>"
            "<path d=\"M12.5 27V15.5a4 4 0 0 1 8 0V27z\" fill=\"%6\"/>"
            "<path d=\"M13.5 26l1.5-8.5 5 1-1.2 7.5z\" fill=\"#ffffff\" stroke=\"%7\" stroke-width=\"0.9\"/>"
            "<path d=\"M15 19.5l3.5 1\" stroke=\"%8\" stroke-width=\"0.9\"/></svg>")
            .arg(L(muted ? "#8da1b8" : "#7faae8", 0.12),
                 L(muted ? "#5b708a" : "#4272bd", 0.12),
                 L(muted ? "#c75348" : "#e03c2d", 0.14),
                 L("#7a1c14", 0.22),
                 L(muted ? "#354559" : "#254a85", 0.24),
                 L("#2f3b37", 0.12),
                 L("#8b95a3", 0.20),
                 L("#9aa3b0", 0.20));
    case ToolbarIconId::Find:
        return QStringLiteral(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 32 32\">"
            "<rect x=\"4\" y=\"6\" width=\"21\" height=\"14\" rx=\"1.4\" fill=\"#ffffff\" stroke=\"%1\" stroke-width=\"1.15\"/>"
            "<path d=\"M4.5 6.8l10 7.2 10-7.2\" fill=\"none\" stroke=\"%2\" stroke-width=\"1\"/>"
            "<rect x=\"20.5\" y=\"8\" width=\"2.6\" height=\"2.4\" fill=\"%3\"/>"
            "<circle cx=\"18\" cy=\"16\" r=\"5.8\" fill=\"#e8f1fc\" fill-opacity=\"0.72\" stroke=\"%4\" stroke-width=\"2\"/>"
            "<path d=\"M13.5 20.5L7.5 26.5\" stroke=\"%5\" stroke-width=\"2.8\" stroke-linecap=\"round\"/></svg>")
            .arg(L("#848e9e", 0.24), L("#b0b8c4", 0.20), L("#6590d6", 0.15), L("#434b57", 0.28), L("#2d333b", 0.28));
    case ToolbarIconId::Send:
        return heritageFolderSvg(FolderIconId::Sent, dark, QString());
    case ToolbarIconId::Attach:
        return QStringLiteral(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 32 32\">"
            "<path d=\"M21.5 10.5l-9.8 9.8a3.2 3.2 0 0 1-4.5-4.5l10.6-10.6a5 5 0 0 1 7.1 7.1L14.3 22.9a6.8 6.8 0 0 1-9.6-9.6l8.8-8.8\" "
            "fill=\"none\" stroke=\"%1\" stroke-width=\"2.2\" stroke-linecap=\"round\"/></svg>")
            .arg(L("#586270", 0.28));
    case ToolbarIconId::Contacts:
        if (muted) {
            return QStringLiteral(
                "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 32 32\">"
                "<rect x=\"6\" y=\"4.5\" width=\"20\" height=\"23\" rx=\"1.6\" fill=\"%1\" stroke=\"%2\" stroke-width=\"1.2\"/>"
                "<rect x=\"6\" y=\"4.5\" width=\"3.5\" height=\"23\" rx=\"0.8\" fill=\"%3\"/>"
                "<rect x=\"12\" y=\"8\" width=\"10.5\" height=\"10.5\" rx=\"1\" fill=\"#ffffff\"/>"
                "<circle cx=\"17.2\" cy=\"11.8\" r=\"2.2\" fill=\"#2c3340\"/>"
                "<path d=\"M13.8 17.5c.6-2.2 2-3 3.4-3s2.8.8 3.4 3z\" fill=\"#2c3340\"/></svg>")
                .arg(L("#475c8f", 0.15), L("#253357", 0.24), L("#2f3f69", 0.16));
        }
        return QStringLiteral(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 32 32\">"
            "<rect x=\"7\" y=\"5\" width=\"19\" height=\"22\" rx=\"1.6\" fill=\"%1\" stroke=\"%2\" stroke-width=\"1.2\"/>"
            "<path d=\"M5.5 9h3M5.5 13h3M5.5 17h3M5.5 21h3M5.5 25h3\" stroke=\"%3\" stroke-width=\"1.5\" stroke-linecap=\"round\"/>"
            "<text x=\"16.8\" y=\"20.5\" text-anchor=\"middle\" font-family=\"Georgia, serif\" font-size=\"14\" font-weight=\"700\" fill=\"#ffffff\">@</text></svg>")
            .arg(L("#7ea4e0", 0.14), L("#36578c", 0.24), L("#3a4352", 0.25));
    case ToolbarIconId::Fonts:
        return QStringLiteral(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 32 32\">"
            "<text x=\"16\" y=\"24\" text-anchor=\"middle\" font-family=\"Georgia, serif\" font-size=\"24\" font-weight=\"600\" fill=\"%1\">A</text></svg>")
            .arg(L("#323c4d", 0.32));
    case ToolbarIconId::SaveDraft:
        return heritageFolderSvg(FolderIconId::Drafts, dark, QString());
    case ToolbarIconId::VoiceLips:
    case ToolbarIconId::AddCc:
    case ToolbarIconId::AddBcc:
        return standardToolbarSvg(id, iconPaletteFor(muted ? ToolbarIconStyle::MutedEditorial : ToolbarIconStyle::SnowLeopardClassic, dark));
    }
    return QString();
}

} // namespace

QPixmap IconSet::toolbarPixmap(ToolbarIconId id,
                               ThemeChoice theme,
                               ToolbarIconStyle style,
                               bool dark,
                               int size,
                               qreal dpr) {
    const bool isUltra = theme == ThemeChoice::UltraModern;
    QString svg;
    if (isUltra) {
        svg = ultraToolbarSvg(id, dark);
    } else if (style == ToolbarIconStyle::PostalHeritage) {
        svg = postalToolbarSvg(id, false, dark);
    } else if (style == ToolbarIconStyle::MutedStationery) {
        svg = postalToolbarSvg(id, true, dark);
    } else {
        svg = standardToolbarSvg(id, iconPaletteFor(style, dark));
    }
    const QString key = QStringLiteral("tb:%1:%2:%3:%4")
                            .arg(static_cast<int>(id))
                            .arg(isUltra ? 1 : 0)
                            .arg(static_cast<int>(style))
                            .arg(dark ? 1 : 0);
    return renderSvgCached(key, svg, size, dpr);
}

QIcon IconSet::toolbarIcon(ToolbarIconId id,
                           ThemeChoice theme,
                           ToolbarIconStyle style,
                           bool dark,
                           int size) {
    QIcon icon;
    icon.addPixmap(toolbarPixmap(id, theme, style, dark, size, 1.0));
    icon.addPixmap(toolbarPixmap(id, theme, style, dark, size, 2.0));
    return icon;
}

QPixmap IconSet::folderPixmap(FolderIconId id,
                              ThemeChoice theme,
                              bool dark,
                              const QString &customName,
                              int size,
                              qreal dpr,
                              FolderIconSet folderSet,
                              const QString &customColorHex) {
    const bool isUltra = theme == ThemeChoice::UltraModern;
    QString svg;
    if (isUltra) {
        svg = ultraFolderSvg(id, dark, customName, customColorHex);
    } else if (folderSet == FolderIconSet::Heritage) {
        svg = heritageFolderSvg(id, dark, customColorHex);
    } else {
        svg = standardFolderSvg(id, customName, customColorHex);
    }
    const QString key = QStringLiteral("fd:%1:%2:%3:%4:%5:%6")
                            .arg(static_cast<int>(id))
                            .arg(isUltra ? 1 : 0)
                            .arg(static_cast<int>(folderSet))
                            .arg(dark ? 1 : 0)
                            .arg(id == FolderIconId::Custom ? customName.toLower() : QString())
                            .arg(id == FolderIconId::Custom ? customColorHex.toLower() : QString());
    return renderSvgCached(key, svg, size, dpr);
}

QIcon IconSet::folderIcon(FolderIconId id,
                          ThemeChoice theme,
                          bool dark,
                          const QString &customName,
                          int size,
                          FolderIconSet folderSet,
                          const QString &customColorHex) {
    QIcon icon;
    icon.addPixmap(folderPixmap(id, theme, dark, customName, size, 1.0, folderSet, customColorHex));
    icon.addPixmap(folderPixmap(id, theme, dark, customName, size, 2.0, folderSet, customColorHex));
    return icon;
}

QIcon IconSet::flagSmallIcon(int size) {
    const QString svg = QStringLiteral(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 14 14\">"
        "<path d=\"M3 2v10\" stroke=\"#c85a17\" stroke-width=\"1.4\"/>"
        "<path d=\"M3.5 2.5h7l-1.8 2.6 1.8 2.6h-7z\" fill=\"#e86f1c\"/></svg>");
    QIcon icon;
    icon.addPixmap(renderSvgCached(QStringLiteral("small:flag"), svg, size, 1.0));
    icon.addPixmap(renderSvgCached(QStringLiteral("small:flag"), svg, size, 2.0));
    return icon;
}

QIcon IconSet::repliedSmallIcon(const QColor &color, int size) {
    const QString hex = color.name(QColor::HexArgb);
    const QString svg = QStringLiteral(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 14 14\" fill=\"none\" stroke=\"%1\" stroke-width=\"1.5\">"
        "<path d=\"M6 3L2 6.5 6 10V7.8c3 0 4.8.8 6 3-.4-3.2-2.4-5.2-6-5.2V3z\"/></svg>")
        .arg(color.name(QColor::HexRgb));
    const QString key = QStringLiteral("small:replied:%1").arg(hex);
    QIcon icon;
    icon.addPixmap(renderSvgCached(key, svg, size, 1.0));
    icon.addPixmap(renderSvgCached(key, svg, size, 2.0));
    return icon;
}

QIcon IconSet::envelopeSmallIcon(const QColor &strokeColor, const QColor &fillColor, int size) {
    const QString svg = QStringLiteral(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 22 16\" fill=\"none\" stroke=\"%1\" stroke-width=\"1.4\">"
        "<rect x=\"1\" y=\"1\" width=\"20\" height=\"14\" rx=\"1.5\" fill=\"%2\"/>"
        "<path d=\"M1.5 2l9.5 7 9.5-7\"/></svg>")
        .arg(strokeColor.name(QColor::HexRgb), fillColor.name(QColor::HexRgb));
    const QString key = QStringLiteral("small:env:%1:%2")
                            .arg(strokeColor.name(QColor::HexArgb), fillColor.name(QColor::HexArgb));
    QIcon icon;
    icon.addPixmap(renderSvgCached(key, svg, size, 1.0));
    icon.addPixmap(renderSvgCached(key, svg, size, 2.0));
    return icon;
}

QIcon IconSet::searchSmallIcon(const QColor &strokeColor, int size) {
    const QString svg = QStringLiteral(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 16 16\" fill=\"none\" stroke=\"%1\" stroke-width=\"1.6\" stroke-linecap=\"round\">"
        "<circle cx=\"7\" cy=\"7\" r=\"4.5\"/><path d=\"M10.5 10.5L14 14\"/></svg>")
        .arg(strokeColor.name(QColor::HexRgb));
    const QString key = QStringLiteral("small:search:%1").arg(strokeColor.name(QColor::HexArgb));
    QIcon icon;
    icon.addPixmap(renderSvgCached(key, svg, size, 1.0));
    icon.addPixmap(renderSvgCached(key, svg, size, 2.0));
    return icon;
}

void IconSet::clearCache() {
    QMutexLocker lock(&g_cacheMutex);
    g_pixmapCache.clear();
}

} // namespace posthutch

// Derives icon/xmail_icon_notext.png from icon/xmail_icon.png (ADR-0084): paints out
// the "Posthutch+" lettering with the surrounding gradient and re-centres the artwork.
// Usage: swift scripts/derive-icon-notext.swift icon/xmail_icon.png icon/xmail_icon_notext.png 55
import AppKit
// usage: notext <src> <dst> <shift>
let a = CommandLine.arguments
let src = NSBitmapImageRep(data: try! Data(contentsOf: URL(fileURLWithPath: a[1])))!
let shift = Int(a[3])!
let W = src.pixelsWide, H = src.pixelsHigh
let rep = NSBitmapImageRep(bitmapDataPlanes: nil, pixelsWide: W, pixelsHigh: H, bitsPerSample: 8, samplesPerPixel: 4, hasAlpha: true, isPlanar: false, colorSpaceName: .deviceRGB, bytesPerRow: W*4, bitsPerPixel: 32)!
var px = [[Double]](repeating: [0,0,0,0], count: W*H)
for y in 0..<H { for x in 0..<W {
  let c = src.colorAt(x: x, y: y)!.usingColorSpace(.deviceRGB)!
  px[y*W+x] = [c.redComponent, c.greenComponent, c.blueComponent, c.alphaComponent]
}}
func avg(_ x: Int, _ y0: Int, _ y1: Int) -> [Double] {
  var s = [0.0,0,0,0]; var n = 0.0
  for y in y0...y1 { for xx in max(0,x-1)...min(W-1,x+1) { let p = px[y*W+xx]; for i in 0..<4 { s[i] += p[i] }; n += 1 } }
  return s.map { $0 / n }
}
// 1. paint out the lettering: per column, interpolate between clean rows above and below
func inpaint(x0: Int, x1: Int, top: Int, bottom: Int) {
  for x in x0...x1 {
    let a0 = avg(x, top-4, top), a1 = avg(x, bottom, bottom+3)
    for y in (top+1)..<bottom {
      let t = Double(y-top) / Double(bottom-top)
      px[y*W+x] = (0..<4).map { a0[$0]*(1-t) + a1[$0]*t }
    }
  }
}
inpaint(x0: 230, x1: 800, top: 738, bottom: 902)
// 2. optionally move the artwork down to re-centre it, refilling the band it leaves
if shift > 0 {
  let x0 = 220, x1 = 810, yTop = 150, yBot = 902, feather = 30
  var copy = px
  for y in stride(from: yBot, through: yTop + shift, by: -1) { for x in x0...x1 {
    let w = Double(min(x - x0, x1 - x, feather)) / Double(feather)
    let n = px[(y-shift)*W+x], o = px[y*W+x]
    copy[y*W+x] = (0..<4).map { n[$0]*w + o[$0]*(1-w) }
  }}
  px = copy
  inpaint(x0: x0, x1: x1, top: yTop, bottom: yTop + shift + 14)
}
for y in 0..<H { for x in 0..<W {
  let p = px[y*W+x]
  rep.setColor(NSColor(deviceRed: p[0], green: p[1], blue: p[2], alpha: p[3]), atX: x, y: y)
}}
try! rep.representation(using: .png, properties: [:])!.write(to: URL(fileURLWithPath: a[2]))

// Draw the branch mark at each native size so the small Finder icons stay sharp.
import CoreGraphics
import Foundation
import ImageIO

let folder = URL(fileURLWithPath: CommandLine.arguments[1], isDirectory: true)
try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
let space = CGColorSpaceCreateDeviceRGB()
let blue = CGColor(red: 0.03, green: 0.19, blue: 0.54, alpha: 1)
let azure = CGColor(red: 0.12, green: 0.48, blue: 1, alpha: 1)
let mint = CGColor(red: 0.34, green: 1, blue: 0.81, alpha: 1)
let white = CGColor(red: 1, green: 1, blue: 1, alpha: 1)

func render(_ pixels: Int, to file: URL) {
    let ctx = CGContext(data: nil, width: pixels, height: pixels, bitsPerComponent: 8,
                        bytesPerRow: pixels * 4, space: space,
                        bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)!
    let scale = CGFloat(pixels) / 1024
    ctx.scaleBy(x: scale, y: scale)
    let tile = CGPath(roundedRect: CGRect(x: 100, y: 100, width: 824, height: 824),
                      cornerWidth: 186, cornerHeight: 186, transform: nil)
    ctx.addPath(tile)
    ctx.clip()
    let gradient = CGGradient(colorsSpace: space, colors: [azure, blue] as CFArray, locations: nil)!
    ctx.drawLinearGradient(gradient, start: CGPoint(x: 210, y: 925),
                           end: CGPoint(x: 800, y: 97), options: [.drawsBeforeStartLocation, .drawsAfterEndLocation])
    ctx.setLineWidth(64)
    ctx.setStrokeColor(white)
    ctx.move(to: CGPoint(x: 365, y: 302))
    ctx.addLine(to: CGPoint(x: 365, y: 720))
    ctx.move(to: CGPoint(x: 365, y: 380))
    ctx.addCurve(to: CGPoint(x: 659, y: 640), control1: CGPoint(x: 365, y: 562),
                 control2: CGPoint(x: 659, y: 422))
    ctx.strokePath()
    func node(_ x: CGFloat, _ y: CGFloat, _ color: CGColor) {
        let circle = CGRect(x: x - 94, y: y - 94, width: 188, height: 188)
        ctx.setFillColor(color)
        ctx.fillEllipse(in: circle)
        ctx.setFillColor(blue)
        ctx.fillEllipse(in: circle.insetBy(dx: 54, dy: 54))
    }
    node(365, 302, white)
    node(365, 720, white)
    node(659, 640, mint)
    let dest = CGImageDestinationCreateWithURL(file as CFURL, "public.png" as CFString, 1, nil)!
    CGImageDestinationAddImage(dest, ctx.makeImage()!, nil)
    precondition(CGImageDestinationFinalize(dest))
}

for size in [16, 32, 128, 256, 512] {
    let name = "icon_\(size)x\(size)"
    render(size, to: folder.appendingPathComponent(name + ".png"))
    render(size * 2, to: folder.appendingPathComponent(name + "@2x.png"))
}

from PIL import Image, ImageDraw

logo = Image.open("codeinloop-src.png.webp").convert("RGBA")
# upscale modestly for a 1920-wide frame; keep crisp-ish
scale = 1.6
lw, lh = int(logo.width * scale), int(logo.height * scale)
logo = logo.resize((lw, lh), Image.LANCZOS)

pad = 16
radius = 16
PW, PH = lw + 2*pad, lh + 2*pad
panel = Image.new("RGBA", (PW, PH), (0, 0, 0, 0))
d = ImageDraw.Draw(panel)
# translucent white rounded panel
d.rounded_rectangle([0, 0, PW-1, PH-1], radius=radius, fill=(255, 255, 255, 235))
panel.alpha_composite(logo, (pad, pad))

panel.save("codeinloop_overlay.png")
print("overlay", panel.size, "-> codeinloop_overlay.png")

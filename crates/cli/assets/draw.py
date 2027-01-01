"""Draws the pictures that `backbone check` asks about. check.png is older and not made here.

    python crates/cli/assets/draw.py

Needs Pillow. The answers are in crates/cli/src/questions.rs.
"""
from pathlib import Path

from PIL import Image, ImageDraw, ImageFont

HERE = Path(__file__).resolve().parent
FONT = HERE.parents[2] / "design/font/Archivo.ttf"
WIDE, HIGH = 720, 480


def font(size):
    return ImageFont.truetype(str(FONT), size)


def save(name, draw):
    picture = Image.new("RGB", (WIDE, HIGH), "white")
    draw(ImageDraw.Draw(picture))
    picture.quantize(32).save(HERE / name, optimize=True)
    print(name, (HERE / name).stat().st_size, "bytes")


def bars(d):
    d.text((40, 24), "Visitors by month", "black", font(30))
    for i, (month, n) in enumerate([("Jan", 40), ("Feb", 65), ("Mar", 88), ("Apr", 120), ("May", 75), ("Jun", 104)]):
        x = 60 + i * 105
        d.rectangle((x, 420 - n * 2.6, x + 70, 420), "#2266aa")
        d.text((x + 35, 428), month, "black", font(26), anchor="ma")
    d.line((40, 420, 690, 420), "black", 2)


def receipt(d):
    rows = [("Item", "Number", "Price for one"), ("Soap", "6", "42"), ("Rice", "2", "310"), ("Tea", "1", "480"), ("Oil", "3", "185")]
    for i, row in enumerate(rows):
        for x, word in zip((60, 300, 460), row):
            d.text((x, 50 + i * 72), word, "black", font(34))
        d.line((50, 104 + i * 72, 670, 104 + i * 72), "gray", 2)


def shapes(d):
    for x, y in [(90, 90), (250, 330), (330, 100), (430, 260), (560, 90), (620, 350), (120, 380)]:
        d.ellipse((x - 42, y - 42, x + 42, y + 42), "#aa3322")
    for x, y in [(200, 200), (480, 400), (560, 220), (360, 400)]:
        d.rectangle((x - 36, y - 36, x + 36, y + 36), "#aa3322")


def window(d):
    d.rectangle((60, 90, 660, 390), "#f2f2f2", "black", 3)
    d.rectangle((60, 90, 660, 146), "#333333")
    d.text((80, 102), "Backup", "white", font(28))
    for i, line in enumerate(["Could not write to D:\\Archive.", "The drive is full.", "Error 0x80070070"]):
        d.text((90, 176 + i * 46), line, "black", font(28))
    d.rectangle((520, 326, 630, 370), "white", "black", 2)
    d.text((575, 334), "OK", "black", font(26), anchor="ma")


for name, draw in [("bars.png", bars), ("receipt.png", receipt), ("shapes.png", shapes), ("window.png", window)]:
    save(name, draw)

"""Runs on the Colab VM (sent there by upscale.py): Real-ESRGAN x4, box-filtered to x2.

Reads /content/in.tar (PNGs), writes /content/out.tar with the same names at twice the size.
The model stays loaded in the kernel between parts.
"""
import concurrent.futures as cf
import os
import subprocess
import sys
import tarfile
import time
import urllib.request

WEIGHTS = {
    "realesrgan-x4plus": "https://github.com/xinntao/Real-ESRGAN/releases/download/v0.1.0/RealESRGAN_x4plus.pth",
    "realesrgan-x4plus-anime": "https://github.com/xinntao/Real-ESRGAN/releases/download/v0.2.2.4/RealESRGAN_x4plus_anime_6B.pth",
}
NAME = os.environ["RH_MODEL"]
TILE, PAD = 512, 16

if globals().get("LOADED") != NAME:
    subprocess.run([sys.executable, "-m", "pip", "install", "-q", "spandrel"], check=True)
    import torch
    from spandrel import ModelLoader

    path = f"/content/{NAME}.pth"
    if not os.path.exists(path):
        urllib.request.urlretrieve(WEIGHTS[NAME], path)
    assert torch.cuda.is_available(), "this runtime has no GPU"
    net = ModelLoader().load_from_file(path).model.eval().cuda().half().to(memory_format=torch.channels_last)
    LOADED = NAME
    print("GPU", torch.cuda.get_device_name(0), flush=True)

import cv2
import numpy as np
import torch
import torch.nn.functional as F


@torch.inference_mode()
def scale(img):
    x = torch.from_numpy(img).cuda().permute(2, 0, 1)[None].half() / 255
    x = F.pad(x, (PAD,) * 4, mode="replicate").contiguous(memory_format=torch.channels_last)
    h, w = img.shape[:2]
    out = torch.empty((3, 2 * h, 2 * w), dtype=torch.uint8, device="cuda")
    for y in range(0, h, TILE):
        for x0 in range(0, w, TILE):
            th, tw = min(TILE, h - y), min(TILE, w - x0)
            r = net(x[:, :, y : y + th + 2 * PAD, x0 : x0 + tw + 2 * PAD]).float()
            r = (r.clamp(0, 1) * 255).round()
            r = F.avg_pool2d(r, 2)[0, :, 2 * PAD : 2 * (PAD + th), 2 * PAD : 2 * (PAD + tw)]
            out[:, 2 * y : 2 * (y + th), 2 * x0 : 2 * (x0 + tw)] = (r + 0.5).floor().byte()
    return out.permute(1, 2, 0).cpu().numpy()


def encode(name, img):
    ok, png = cv2.imencode(".png", img, [cv2.IMWRITE_PNG_COMPRESSION, 3])
    assert ok
    return name, png.tobytes()


t0, pixels, jobs = time.time(), 0, []
with cf.ThreadPoolExecutor(os.cpu_count()) as pool, tarfile.open("/content/in.tar") as tar:
    for m in tar:
        # RGB order in and out: the model was trained on RGB.
        bgr = cv2.imdecode(np.frombuffer(tar.extractfile(m).read(), np.uint8), cv2.IMREAD_COLOR)
        hd = scale(bgr[:, :, ::-1].copy())
        pixels += bgr.shape[0] * bgr.shape[1]
        jobs.append(pool.submit(encode, m.name, hd[:, :, ::-1]))
    os.makedirs("/content/out", exist_ok=True)
    with tarfile.open("/content/out.tar", "w") as out:
        import io

        for j in jobs:
            name, data = j.result()
            info = tarfile.TarInfo(name)
            info.size = len(data)
            out.addfile(info, io.BytesIO(data))
s = time.time() - t0
print(f"{len(jobs)} images, {pixels / 1e6:.1f} Mpx in {s:.0f} s ({pixels / 1e6 / s:.2f} Mpx/s)", flush=True)

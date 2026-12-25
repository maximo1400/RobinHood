"""Runs on the Colab VM (sent there by video.py): frames RH_FIRST .. RH_FIRST + RH_COUNT of /content/movie.vid,
decoded by the VM's ffmpeg, upscaled to 2x and written as JPEGs into /content/out.tar."""
import concurrent.futures as cf
import io
import os
import subprocess
import sys
import tarfile
import time
import urllib.request

BASE = "https://github.com/xinntao/Real-ESRGAN/releases/download/"
WEIGHTS = {
    "realesrgan-x4plus": BASE + "v0.1.0/RealESRGAN_x4plus.pth",
    "realesr-general-x4v3": BASE + "v0.2.5.0/realesr-general-x4v3.pth",
}
NAME = os.environ["RH_MODEL"]
W, H = int(os.environ["RH_W"]), int(os.environ["RH_H"])
FIRST, COUNT = int(os.environ["RH_FIRST"]), int(os.environ["RH_COUNT"])
DETAIL = float(os.environ["RH_DETAIL"])
BATCH = 4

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
def scale(rgb):
    x = torch.from_numpy(rgb).cuda().permute(0, 3, 1, 2).half() / 255
    r = net(x.contiguous(memory_format=torch.channels_last)).float().clamp(0, 1)
    r = F.interpolate(r, size=(2 * H, 2 * W), mode="area")
    # As rhhdpack's colour fix: all of the original's local colour back, and DETAIL of the grain the model removed.
    lost = x.float() - F.avg_pool2d(r, 2)
    low = F.avg_pool2d(F.pad(lost, (4,) * 4, mode="replicate"), 9, 1)
    lost = low + DETAIL * (lost - low)
    r = (r + F.interpolate(lost, scale_factor=2, mode="bilinear", align_corners=False)).clamp(0, 1)
    return (r * 255).round().byte().permute(0, 2, 3, 1).cpu().numpy()


def encode(i, rgb):
    ok, data = cv2.imencode(".jpg", rgb[:, :, ::-1], [cv2.IMWRITE_JPEG_QUALITY, 92])
    assert ok
    return i, data.tobytes()


t0, jobs = time.time(), []
# Every frame once, by number: no dropping or doubling to fit a frame rate.
cmd = ["ffmpeg", "-v", "error", "-i", "/content/movie.vid", "-an", "-fps_mode", "passthrough",
       "-vf", f"select=between(n\\,{FIRST}\\,{FIRST + COUNT - 1})", "-f", "rawvideo", "-pix_fmt", "rgb24", "-"]
if "fps_mode" not in subprocess.run(["ffmpeg", "-h", "full"], capture_output=True, text=True).stdout:
    cmd[cmd.index("-fps_mode")] = "-vsync"
dec = subprocess.Popen(cmd, stdout=subprocess.PIPE)
with cf.ThreadPoolExecutor(os.cpu_count()) as pool, tarfile.open("/content/out.tar", "w") as out:
    n = 0
    while n < COUNT:
        raw = dec.stdout.read(W * H * 3 * min(BATCH, COUNT - n))
        got = len(raw) // (W * H * 3)
        if not got:
            break
        for img in scale(np.frombuffer(raw, np.uint8).reshape(got, H, W, 3).copy()):
            jobs.append(pool.submit(encode, FIRST + n, img))
            n += 1
    dec.stdout.close()
    dec.wait()
    for j in jobs:
        i, data = j.result()
        info = tarfile.TarInfo(f"{i:05}.jpg")
        info.size = len(data)
        out.addfile(info, io.BytesIO(data))
assert n == COUNT, f"decoded {n} of {COUNT} frames"
print(f"{n} frames in {time.time() - t0:.0f} s", flush=True)

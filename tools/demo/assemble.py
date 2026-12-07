"""상황별 영상 여섯 편을 챕터가 있는 통합본으로 묶는다."""
import json
from pathlib import Path
import subprocess
import tempfile

demo = Path("docs/demo")
chapters = ["처음 시작하기", "호스트를 거쳐 VDI에 적용하기", "Mac으로 변경 가져오기",
            "오프라인 전달과 터미널 적용", "파일과 폴더 공유", "프로젝트 설정과 충돌 복구"]


def ffmpeg(*args):
    subprocess.run(["ffmpeg", "-y", "-loglevel", "error", *args], check=True)


with tempfile.TemporaryDirectory() as work:
    files = []
    metadata = [";FFMETADATA1"]
    end = 0
    for index, title in enumerate(chapters, 1):
        source, = demo.glob(f"{index:02}-*.mp4")
        stream, = json.loads(subprocess.check_output([
            "ffprobe", "-v", "error", "-select_streams", "v",
            "-show_streams", "-of", "json", source]))["streams"]
        assert (stream["codec_name"], stream["pix_fmt"], stream["r_frame_rate"]) == ("h264", "yuv420p", "25/1")
        start = end
        end += int(stream["nb_frames"])
        metadata.extend(["[CHAPTER]", "TIMEBASE=1/25", f"START={start}", f"END={end}", f"title={title}"])
        if (stream["width"], stream["height"]) != (1920, 1080):
            target = Path(work, f"{index}.mp4")
            ffmpeg("-i", source, "-vf", "scale=-2:1080:flags=lanczos,pad=1920:1080:(ow-iw)/2:0:color=0x18212a,setsar=1",
                   "-c:v", "libx264", "-threads", "4", "-preset", "veryfast", "-crf", "18", target)
            source = target
        files.append(f"file '{source.resolve()}'")
    listing = Path(work, "files")
    listing.write_text("\n".join(files))
    meta = Path(work, "chapters")
    meta.write_text("\n".join(metadata))
    ffmpeg("-f", "concat", "-safe", "0", "-i", listing, "-i", meta,
           "-map", "0:v", "-map_chapters", "1", "-c:v", "copy", "-movflags", "+faststart",
           demo / "00-full-walkthrough.mp4")

#!/usr/bin/env bash
# 用 codex 的 image_generation 工具生成一张图片并保存到项目里。
#
# 用法:
#   scripts/gen-image.sh <输出png路径> <prompt文件> [参考图...]
# 例子:
#   scripts/gen-image.sh assets/illustrations/morning.png design/prompts/morning.txt design/mascot/bobo-reference-sheet.png
#
# 做法: codex 只负责生图（不让它在沙箱里拷文件，那一步不稳定），
#       生成的图片落在 ~/.codex/generated_images/<session>/*.png，
#       本脚本用 --json 拿到会话 id，找到本次生成的 png 并拷到目标路径（可并行运行多个）。
set -euo pipefail

out="$1"; prompt_file="$2"; shift 2
root="$(cd "$(dirname "$0")/.." && pwd)"
gen_dir="$HOME/.codex/generated_images"
log_dir="$root/design/logs"
mkdir -p "$log_dir" "$(dirname "$out")"

name="$(basename "$out" .png)"
marker="$(mktemp)"
img_args=()
for ref in "$@"; do img_args+=(-i "$ref"); done

{
  echo "Use your image generation tool to create exactly ONE image. Do not run shell commands, do not write any files, do not write code. Just generate the image and reply 'done'."
  if [ $# -gt 0 ]; then
    echo "The attached image(s) are references. Keep the mascot character's identity, shape, colors, proportions and drawing style consistent with them, unless the prompt below explicitly says to change something."
  fi
  echo
  cat "$prompt_file"
} | codex exec --json --skip-git-repo-check -s read-only -C "$root" "${img_args[@]}" - \
    > "$log_dir/$name.log" 2>&1 || true

# 优先按会话 id 定位（支持多张图并行生成）；拿不到时退回「比标记文件新的最新 png」
thread_id="$(grep -o '"thread_id":"[^"]*"' "$log_dir/$name.log" | head -1 | cut -d'"' -f4 || true)"
search_dir="$gen_dir"
if [ -n "$thread_id" ] && [ -d "$gen_dir/$thread_id" ]; then search_dir="$gen_dir/$thread_id"; fi
latest="$(find "$search_dir" -type f -name '*.png' -newer "$marker" -printf '%T@ %p\n' 2>/dev/null \
          | sort -n | tail -1 | cut -d' ' -f2-)"
rm -f "$marker"

if [ -z "$latest" ]; then
  echo "没有找到新生成的图片，查看日志: $log_dir/$name.log" >&2
  exit 1
fi

cp "$latest" "$out"
echo "saved: $out  (from $latest)"

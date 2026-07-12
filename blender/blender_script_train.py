import bpy
import os

from datetime import datetime

# Output folder
date_str = datetime.now().strftime("%Y-%m-%d_%H-%M-%S")
output_dir = os.path.join(bpy.path.abspath("//"), "output",f"train_{date_str}")


# Create the folder if it does not exist
if not os.path.exists(output_dir):
    os.makedirs(output_dir)

# Parameters
# 250 frames = 10 sec, 50 = 2 sec (25 frames/sec)
start_frame = 100
end_frame = 150

scene = bpy.context.scene

# JPG format + quality
scene.render.image_settings.file_format = 'JPEG'
scene.render.image_settings.quality = 90  # 0 to 100

# Loop over the frames
for frame in range(start_frame, end_frame + 1):
    scene.frame_set(frame)

    filename = f"frame_{frame:09d}.jpg"
    filepath = os.path.join(output_dir, filename)

    scene.render.filepath = filepath

    bpy.ops.render.render(write_still=True)

print("JPG render finished!")
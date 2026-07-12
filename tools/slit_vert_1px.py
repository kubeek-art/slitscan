import cv2
import numpy as np
import os
from datetime import datetime

input_dir = "models/output2"
files = sorted(os.listdir(input_dir))

# Read first image
first = cv2.imread(os.path.join(input_dir, files[0]))
h, w, _ = first.shape

# Slice position (center)
slice_x = w // 2

# Final image
result = np.zeros((h, len(files), 3), dtype=np.uint8)

for i, file in enumerate(reversed(files)):
    img = cv2.imread(os.path.join(input_dir, file))

    # Extract vertical column
    column = img[:, (slice_x):(slice_x+1)]

    # Place into the final image
    result[:, (i):((i+1))] = column

date_str = datetime.now().strftime("%Y-%m-%d_%H-%M-%S")
output_filename = f"outputs/output_vert_1px/slitscan_{date_str}.png"
cv2.imwrite(output_filename, result)

print("Slit-scan generated!")
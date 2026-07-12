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
slice_y = h // 2

# process iteration
iteration = 1

# Final image
result = np.zeros((iteration*len(files),w, 3), dtype=np.uint8)
for j in range(iteration):

    for i, file in enumerate(reversed(files)):
        img = cv2.imread(os.path.join(input_dir, file))
        #print(file)
        # Extract row
        row = img[(slice_y):(slice_y+1),:]

        # Place into the final image
        result[((j*len(files))+i):((j*len(files))+(i+1)),:] = row

date_str = datetime.now().strftime("%Y-%m-%d_%H-%M-%S")
output_filename = f"outputs/output_hor_1px/slitscan_{date_str}.png"
cv2.imwrite(output_filename, result)

print("Slit-scan generated!")
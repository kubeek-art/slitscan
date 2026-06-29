import cv2
import numpy as np
import os
import argparse
from datetime import datetime
import sys

def create_slitscan(input_dir, output_dir=None, mode="vertical", start_frame=0, end_frame=None, slice_pos=None, slice_end=None, slice_size=1, reverse=False, iterations=1):
    """
    Creates a slitscan from a sequence of images in input_dir.
    
    Args:
        input_dir (str): Directory containing image frames.
        output_dir (str): Directory where the result will be saved.
        mode (str): "vertical" or "horizontal" slitscan.
        start_frame (int): Index of the first frame to include.
        end_frame (int): Index of the last frame to include (inclusive).
        slice_pos (int): Position of the slice (default: center).
        slice_end (int): End position of the slice for moving slitscan (default: fixed at slice_pos).
        slice_size (int): Size of the slice in pixels.
        reverse (bool): Whether to process the selected frames in reverse order.
        iterations (int): Number of times to repeat the frame sequence.
    """
    if not os.path.exists(input_dir):
        print(f"Error: input directory {input_dir} does not exist.")
        return

    files = sorted([f for f in os.listdir(input_dir) if f.lower().endswith(('.png', '.jpg', '.jpeg', '.tiff', '.bmp'))])
    
    if not files:
        print(f"No image files found in {input_dir}")
        return

    # Handle range selection
    if end_frame is None:
        end_frame = len(files) - 1
    
    selected_files = files[start_frame:end_frame + 1]
    
    if reverse:
        selected_files = list(reversed(selected_files))
    
    if not selected_files:
        print("No files selected with the given range.")
        return

    print(f"Processing {len(selected_files)} frames from {start_frame} to {end_frame}...")

    # Load first image to get dimensions
    first_img_path = os.path.join(input_dir, selected_files[0])
    first_img = cv2.imread(first_img_path)
    if first_img is None:
        print(f"Could not read first image at {first_img_path}")
        return
    
    h, w, _ = first_img.shape

    # Set default slice position to center if not provided
    if mode == "vertical":
        if slice_pos is None:
            slice_pos = w // 2
        if slice_end is None:
            slice_end = slice_pos
        # Image finale dimensions: height remains same, width depends on number of files, slice size and iterations
        result = np.zeros((h, len(selected_files) * slice_size * iterations, 3), dtype=np.uint8)
    else: # horizontal
        if slice_pos is None:
            slice_pos = h // 2
        if slice_end is None:
            slice_end = slice_pos
        # Image finale dimensions: width remains same, height depends on number of files, slice size and iterations
        result = np.zeros((len(selected_files) * slice_size * iterations, w, 3), dtype=np.uint8)

    # Process files
    # Note: original scripts used reversed(files) in some cases, but typically slitscans represent time.
    # I'll stick to chronological order (sorted) as default, but we can make it an option if needed.
    # The user didn't specify reverse, so I'll follow the logical time progression.
    
    num_files = len(selected_files)
    for j in range(iterations):
        for i, file in enumerate(selected_files):
            img_path = os.path.join(input_dir, file)
            img = cv2.imread(img_path)
            
            if img is None:
                print(f"Warning: could not read {file}, skipping.")
                continue

            # Calculate base index for current iteration
            idx = (j * num_files) + i

            # Calculate current slice position if it's a moving slitscan
            if num_files > 1:
                curr_pos = int(slice_pos + (slice_end - slice_pos) * (i / (num_files - 1)))
            else:
                curr_pos = slice_pos

            if mode == "vertical":
                # Extract vertical slice
                if slice_size == 1:
                    col = img[:, curr_pos:(curr_pos + 1)]
                else:
                    half = slice_size // 2
                    col = img[:, (curr_pos - half):(curr_pos - half + slice_size)]
                
                # Ensure the slice width matches slice_size (handle boundaries)
                if col.shape[1] < slice_size:
                    temp = np.zeros((h, slice_size, 3), dtype=np.uint8)
                    temp[:, :col.shape[1]] = col
                    col = temp
                    
                result[:, (idx * slice_size):((idx + 1) * slice_size)] = col
            else:
                # Horizontal slice
                if slice_size == 1:
                    row = img[curr_pos:(curr_pos + 1), :]
                else:
                    half = slice_size // 2
                    row = img[(curr_pos - half):(curr_pos - half + slice_size), :]
                
                if row.shape[0] < slice_size:
                    temp = np.zeros((slice_size, w, 3), dtype=np.uint8)
                    temp[:row.shape[0], :] = row
                    row = temp
                    
                result[(idx * slice_size):((idx + 1) * slice_size), :] = row

    # Save output
    if output_dir is None:
        output_dir = "outputs"
    
    if not os.path.exists(output_dir):
        os.makedirs(output_dir)
        
    date_str = datetime.now().strftime("%Y-%m-%d_%H-%M-%S")
    filename = f"slitscan_{mode}_{date_str}.jpg"
    output_path = os.path.join(output_dir, filename)
    
    cv2.imwrite(output_path, result, [cv2.IMWRITE_JPEG_QUALITY, 100])
    print(f"Slit-scan saved to {output_path}")

def main():
    parser = argparse.ArgumentParser(description="Generate a slitscan image from a sequence of frames.")
    parser.add_argument("input_dir", help="Directory containing the input image frames")
    parser.add_argument("--output_dir", help="Directory to save the output image", default="outputs")
    parser.add_argument("--mode", choices=["vertical", "horizontal"], default="vertical", help="Slitscan mode (default: vertical)")
    parser.add_argument("--start", type=int, default=0, help="Start frame index (default: 0)")
    parser.add_argument("--end", type=int, help="End frame index (default: last frame)")
    parser.add_argument("--pos", type=int, help="Position of the slice (default: center)")
    parser.add_argument("--pos_end", type=int, help="End position of the slice for moving slitscan (default: fixed at --pos)")
    parser.add_argument("--size", type=int, default=1, help="Size of the slice in pixels (default: 1)")
    parser.add_argument("--reverse", action="store_true", help="Process frames in reverse order")
    parser.add_argument("--iterations", type=int, default=1, help="Number of times to repeat the frame sequence (default: 1)")
    
    args = parser.parse_args()
    
    create_slitscan(
        input_dir=args.input_dir,
        output_dir=args.output_dir,
        mode=args.mode,
        start_frame=args.start,
        end_frame=args.end,
        slice_pos=args.pos,
        slice_end=args.pos_end,
        slice_size=args.size,
        reverse=args.reverse,
        iterations=args.iterations
    )

if __name__ == "__main__":
    # To use command line arguments:
    #main()
    output_dir = "outputs"
    # Naomie
    input_dir = "/media/data/slitscan/video/output/GX010552_2026-06-13_16-30-47"

    # Moving slice from left to right (0 to width)
    create_slitscan(input_dir=input_dir, output_dir=output_dir, start_frame=5093, end_frame=6093, mode="", slice_size=1)

import cv2
import numpy as np
import os
import argparse
from datetime import datetime
import sys

def process_average(input_dir, output_dir=None, mode="mean", start_frame=0, end_frame=None, slice_size=1):
    """
    Creates an average-like image from a sequence of frames in input_dir.
    
    Args:
        input_dir (str): Directory containing image frames.
        output_dir (str): Directory where the result will be saved.
        mode (str): Type of average ("mean", "median", "min", "max").
        start_frame (int): Index of the first frame to include.
        end_frame (int): Index of the last frame to include (inclusive).
        slice_size (int): Spatial window size (blur) if > 1.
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
    
    if not selected_files:
        print("No files selected with the given range.")
        return

    print(f"Processing {len(selected_files)} frames for {mode} average...")

    # Load first image to get dimensions
    first_img_path = os.path.join(input_dir, selected_files[0])
    first_img = cv2.imread(first_img_path)
    if first_img is None:
        print(f"Could not read first image at {first_img_path}")
        return
    
    h, w, _ = first_img.shape
    
    # Initialize variables for processing
    if mode == "mean":
        accumulator = np.zeros((h, w, 3), dtype=np.float64)
    elif mode == "min":
        accumulator = np.full((h, w, 3), 255, dtype=np.uint8)
    elif mode == "max":
        accumulator = np.zeros((h, w, 3), dtype=np.uint8)
    elif mode == "median":
        frame_list = []
    else:
        print(f"Unknown mode: {mode}. Defaulting to mean.")
        mode = "mean"
        accumulator = np.zeros((h, w, 3), dtype=np.float64)

    for i, file in enumerate(selected_files):
        img_path = os.path.join(input_dir, file)
        img = cv2.imread(img_path)
        
        if img is None:
            print(f"Warning: could not read {file}, skipping.")
            continue
        
        # Apply slice_size (spatial windowing) if requested
        if slice_size > 1:
            img = cv2.blur(img, (slice_size, slice_size))

        if mode == "mean":
            accumulator += img.astype(np.float64)
        elif mode == "min":
            accumulator = np.minimum(accumulator, img)
        elif mode == "max":
            accumulator = np.maximum(accumulator, img)
        elif mode == "median":
            frame_list.append(img)
        
        if (i + 1) % 50 == 0:
            print(f"Read {i + 1}/{len(selected_files)} frames...")

    # Finalize result
    if mode == "mean":
        result = (accumulator / len(selected_files)).astype(np.uint8)
    elif mode == "median":
        if not frame_list:
            print("No frames were successfully read.")
            return
        print("Calculating median (this may take a while for many frames)...")
        # For median, we stack and compute along time axis
        # Note: this can be memory intensive
        try:
            stack = np.stack(frame_list, axis=0)
            result = np.median(stack, axis=0).astype(np.uint8)
        except MemoryError:
            print("Error: Too many frames for median in memory. Try a smaller range.")
            return
    elif mode in ["min", "max"]:
        result = accumulator
    else:
        result = first_img # Fallback

    # Save output
    if output_dir is None:
        output_dir = "outputs"
    
    if not os.path.exists(output_dir):
        os.makedirs(output_dir)
        
    date_str = datetime.now().strftime("%Y-%m-%d_%H-%M-%S")
    filename = f"average_{mode}_{date_str}.png"
    output_path = os.path.join(output_dir, filename)
    
    cv2.imwrite(output_path, result)
    print(f"Average image saved to {output_path}")

def main():
    parser = argparse.ArgumentParser(description="Generate an average image from a sequence of frames.")
    parser.add_argument("input_dir", help="Directory containing the input image frames")
    parser.add_argument("--output_dir", help="Directory to save the output image", default="outputs")
    parser.add_argument("--mode", choices=["mean", "median", "min", "max"], default="mean", help="Average type (default: mean)")
    parser.add_argument("--start", type=int, default=0, help="Start frame index (default: 0)")
    parser.add_argument("--end", type=int, help="End frame index (default: last frame)")
    parser.add_argument("--size", type=int, default=1, help="Window size for spatial blur (default: 1)")
    
    args = parser.parse_args()
    
    process_average(
        input_dir=args.input_dir,
        output_dir=args.output_dir,
        mode=args.mode,
        start_frame=args.start,
        end_frame=args.end,
        slice_size=args.size
    )

if __name__ == "__main__":
    # main()
    
    # Examples
    input_dir = "video/output/MVI_2229_2026-04-06_17-58-33"
    process_average(input_dir=input_dir, mode="min", slice_size=1)
    
    #main()

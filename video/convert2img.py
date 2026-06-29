import os
import cv2
from datetime import datetime
import argparse
import sys

def extract_frames(video_path, output_root="video/output"):
    """
    Extracts all frames from a video file and saves them as images in a new folder.
    
    The output folder is named <video_filename>_<current_datetime>.
    """
    if not os.path.exists(video_path):
        print(f"Error: video file {video_path} does not exist.")
        return

    # Extract base name without extension
    video_filename = os.path.basename(video_path)
    video_name, _ = os.path.splitext(video_filename)
    
    # Create output directory name with date
    date_str = datetime.now().strftime("%Y-%m-%d_%H-%M-%S")
    output_dir_name = f"{video_name}_{date_str}"
    output_path = os.path.join(output_root, output_dir_name)
    
    # Create the directory
    if not os.path.exists(output_path):
        os.makedirs(output_path)
        print(f"Created output directory: {output_path}")

    # Open video file
    cap = cv2.VideoCapture(video_path)
    if not cap.isOpened():
        print(f"Error: Could not open video {video_path}")
        return

    frame_count = int(cap.get(cv2.CAP_PROP_FRAME_COUNT))
    print(f"Extracting {frame_count} frames from {video_filename}...")

    count = 0
    while True:
        ret, frame = cap.read()
        if not ret:
            break
        
        # Save frame as PNG
        # Formatting count with leading zeros for consistent file naming
        frame_filename = f"frame_{count:09d}.png"
        frame_path = os.path.join(output_path, frame_filename)
        cv2.imwrite(frame_path, frame, [cv2.IMWRITE_PNG_COMPRESSION,0])
        
        count += 1
        if count % 100 == 0:
            print(f"Processed {count}/{frame_count} frames...")

    cap.release()
    print(f"Finished. Extracted {count} frames to {output_path}")
    return output_path

def main():
    parser = argparse.ArgumentParser(description="Extract frames from a video file to an image sequence.")
    parser.add_argument("video_path", help="Path to the input video file (e.g., .mp4)")
    parser.add_argument("--output_root", default="video/output", help="Root directory for extracted frames (default: video/output)")
    
    args = parser.parse_args()
    
    extract_frames(args.video_path, args.output_root)

if __name__ == "__main__":
    #main()

    # extract_frames("input/MVI_2161.MP4", output_root="output")
    # extract_frames("input/MVI_2162.MP4", output_root="output")
    extract_frames("/media/data/slitscan/video/input/GX010552.MP4", output_root="/media/data/slitscan/video/output")
    #extract_frames("/media/data/slitscan/video/input/GX010520.MP4", output_root="/media/data/slitscan/video/output")
    # extract_frames("input/MVI_2180.MP4", output_root="output")

#!/usr/bin/env python3
"""
Check that all source files have appropriate license headers.
"""

import sys
from pathlib import Path

EXPECTED_HEADERS = {
    '.rs': '// Copyright (c) 2024 SynEvid Contributors\n// SPDX-License-Identifier: MIT OR Apache-2.0',
    '.ts': '// Copyright (c) 2024 SynEvid Contributors\n// SPDX-License-Identifier: MIT OR Apache-2.0',
    '.js': '// Copyright (c) 2024 SynEvid Contributors\n// SPDX-License-Identifier: MIT OR Apache-2.0',
    '.py': '# Copyright (c) 2024 SynEvid Contributors\n# SPDX-License-Identifier: MIT OR Apache-2.0',
    '.sh': '# Copyright (c) 2024 SynEvid Contributors\n# SPDX-License-Identifier: MIT OR Apache-2.0',
    '.toml': '# Copyright (c) 2024 SynEvid Contributors\n# SPDX-License-Identifier: MIT OR Apache-2.0',
}

EXCLUDE_DIRS = {'target', 'node_modules', '.git', 'dist', 'build', 'coverage-report', '__pycache__', '.pytest_cache'}
EXCLUDE_FILES = {'Cargo.lock', 'package-lock.json', 'yarn.lock', 'pnpm-lock.yaml'}

def check_file(filepath: Path) -> bool:
    """Check if file has correct license header."""
    if filepath.name in EXCLUDE_FILES:
        return True
    
    if any(part in EXCLUDE_DIRS for part in filepath.parts):
        return True
    
    suffix = filepath.suffix
    if suffix not in EXPECTED_HEADERS:
        return True  # Skip unknown file types
    
    try:
        content = filepath.read_text(encoding='utf-8')
    except UnicodeDecodeError:
        return True  # Skip binary files
    
    if not content.strip():
        return True  # Empty file
    
    expected = EXPECTED_HEADERS[suffix]
    # Check first 10 lines for header
    lines = content.split('\n')[:10]
    header_text = '\n'.join(lines)
    
    # Look for SPDX identifier
    if 'SPDX-License-Identifier' not in header_text:
        print(f"MISSING LICENSE HEADER: {filepath}")
        return False
    
    return True

def main():
    root = Path.cwd()
    failed = []
    
    for ext in EXPECTED_HEADERS:
        for filepath in root.rglob(f'*{ext}'):
            if not check_file(filepath):
                failed.append(filepath)
    
    if failed:
        print(f"\nFAILED: {len(failed)} files missing license headers")
        sys.exit(1)
    
    print("All files have valid license headers")
    sys.exit(0)

if __name__ == '__main__':
    main()
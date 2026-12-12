#!/usr/bin/env python3
"""
Coverage threshold checker for Phase 9 Gate G9.
Validates that Rust code coverage meets minimum thresholds.
"""

import sys
import re
from pathlib import Path

def parse_lcov(lcov_path: Path) -> dict:
    """Parse lcov.info and return coverage statistics."""
    with open(lcov_path, 'r') as f:
        content = f.read()
    
    # Parse lcov format
    files = {}
    current_file = None
    lines_hit = 0
    lines_found = 0
    branches_hit = 0
    branches_found = 0
    
    for line in content.split('\n'):
        line = line.strip()
        if line.startswith('SF:'):
            current_file = line[3:]
            files[current_file] = {'lines_hit': 0, 'lines_found': 0, 'branches_hit': 0, 'branches_found': 0}
        elif line.startswith('DA:') and current_file:
            # DA:<line>,<hit>
            parts = line[3:].split(',')
            if len(parts) == 2:
                hit = int(parts[1])
                files[current_file]['lines_found'] += 1
                if hit > 0:
                    files[current_file]['lines_hit'] += 1
        elif line.startswith('BRDA:') and current_file:
            # BRDA:<line>,<block>,<branch>,<hit>
            parts = line[5:].split(',')
            if len(parts) == 4 and parts[3] != '-':
                hit = int(parts[3])
                files[current_file]['branches_found'] += 1
                if hit > 0:
                    files[current_file]['branches_hit'] += 1
        elif line == 'end_of_record':
            current_file = None
    
    # Aggregate totals
    total_lines_hit = sum(f['lines_hit'] for f in files.values())
    total_lines_found = sum(f['lines_found'] for f in files.values())
    total_branches_hit = sum(f['branches_hit'] for f in files.values())
    total_branches_found = sum(f['branches_found'] for f in files.values())
    
    line_coverage = (total_lines_hit / total_lines_found * 100) if total_lines_found > 0 else 0
    branch_coverage = (total_branches_hit / total_branches_found * 100) if total_branches_found > 0 else 0
    
    return {
        'files': len(files),
        'lines_hit': total_lines_hit,
        'lines_found': total_lines_found,
        'line_coverage': line_coverage,
        'branches_hit': total_branches_hit,
        'branches_found': total_branches_found,
        'branch_coverage': branch_coverage,
    }

def main():
    if len(sys.argv) < 4:
        print("Usage: check-coverage.py <lcov.info> <min_line_coverage> <min_branch_coverage>")
        sys.exit(1)
    
    lcov_path = Path(sys.argv[1])
    min_line = float(sys.argv[2])
    min_branch = float(sys.argv[3])
    
    if not lcov_path.exists():
        print(f"ERROR: lcov file not found: {lcov_path}")
        sys.exit(1)
    
    stats = parse_lcov(lcov_path)
    
    print(f"Coverage Report:")
    print(f"  Files analyzed: {stats['files']}")
    print(f"  Line coverage:  {stats['line_coverage']:.2f}% ({stats['lines_hit']}/{stats['lines_found']})")
    print(f"  Branch coverage: {stats['branch_coverage']:.2f}% ({stats['branches_hit']}/{stats['branches_found']})")
    print(f"  Thresholds:     Line >= {min_line}%, Branch >= {min_branch}%")
    
    success = True
    if stats['line_coverage'] < min_line:
        print(f"FAIL: Line coverage {stats['line_coverage']:.2f}% < {min_line}%")
        success = False
    else:
        print(f"PASS: Line coverage {stats['line_coverage']:.2f}% >= {min_line}%")
    
    if stats['branch_coverage'] < min_branch:
        print(f"FAIL: Branch coverage {stats['branch_coverage']:.2f}% < {min_branch}%")
        success = False
    else:
        print(f"PASS: Branch coverage {stats['branch_coverage']:.2f}% >= {min_branch}%")
    
    if not success:
        sys.exit(1)
    
    print("All coverage thresholds met!")

if __name__ == '__main__':
    main()
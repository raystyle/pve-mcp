Get-Process pve-mcp -ErrorAction SilentlyContinue |
  Where-Object { $_.Path -like '*target*debug*' } |
  ForEach-Object {
    Write-Output "killing $($_.Id) $($_.Path)"
    Stop-Process -Id $_.Id -Force
  }
Get-Process pve-mcp, pve-cli -ErrorAction SilentlyContinue |
  Group-Object Path |
  Select-Object Count, Name |
  Format-Table -AutoSize

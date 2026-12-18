$ErrorActionPreference = 'Stop'
[Console]::OutputEncoding = [System.Text.UTF8Encoding]::new($false)
$items = @(Get-Disk | Where-Object {
    $_.BusType -eq 'USB' -and !$_.IsBoot -and !$_.IsSystem -and !$_.IsOffline
} | ForEach-Object {
    $disk = $_
    $roots = @(Get-Partition -DiskNumber $disk.Number -ErrorAction SilentlyContinue |
        Where-Object { $_.DriveLetter -match '^[A-Za-z]$' } |
        ForEach-Object { "$($_.DriveLetter):\" })
    [PSCustomObject]@{
        id = "Disk $($disk.Number)"
        name = $disk.FriendlyName
        bytes = $disk.Size
        roots = $roots
    }
})
ConvertTo-Json -InputObject $items -Compress

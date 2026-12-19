$ErrorActionPreference = 'Stop'
[Console]::OutputEncoding = [System.Text.UTF8Encoding]::new($false)
$items = @(Get-Disk | Where-Object {
    $_.BusType -eq 'USB' -and !$_.IsBoot -and !$_.IsSystem -and !$_.IsOffline
} | ForEach-Object {
    $disk = $_
    $parts = @(Get-Partition -DiskNumber $disk.Number -ErrorAction SilentlyContinue | Sort-Object PartitionNumber)
    $roots = @($parts |
        Where-Object { $_.DriveLetter -match '^[A-Za-z]$' } |
        ForEach-Object { "$($_.DriveLetter):\" })
    # The EFI partition can be mounted without a drive letter. Only use
    # volume GUIDs reported for this USB, never arbitrary mount directories.
    $hidden = @($parts | Where-Object { $_.DriveLetter -notmatch '^[A-Za-z]$' } |
        ForEach-Object { $_.AccessPaths } |
        Where-Object { $_ -like '*Volume{*' } | Sort-Object -Unique)
    # Recognize the two-partition Asarus layout. Keep all volume handles for
    # raw writer locking, but put the ISO drive first in the UI.
    $split = $null
    if ($parts.Count -eq 2 -and $disk.NumberOfPartitions -eq 2 -and
        $parts[0].PartitionNumber -eq 1 -and $parts[0].Offset -eq 1MB -and
        $parts[0].Size -eq 512MB -and $parts[1].PartitionNumber -eq 2 -and
        $parts[1].Offset -eq 513MB -and $parts[1].DriveLetter -match '^[A-Za-z]$' -and
        !$parts[0].IsBoot -and !$parts[0].IsSystem) {
        $data = "$($parts[1].DriveLetter):\"
        $boot = $null
        if ($parts[0].DriveLetter -match '^[A-Za-z]$') {
            $boot = "$($parts[0].DriveLetter):\"
            $roots = @($data, $boot)
        } else {
            $boot = $parts[0].AccessPaths | Where-Object { $_ -like '*Volume{*' } | Select-Object -First 1
        }
        $split = [PSCustomObject]@{ boot = $boot; data = $data }
    }
    [PSCustomObject]@{
        split = $split
        id = "Disk $($disk.Number)"
        name = $disk.FriendlyName
        bytes = $disk.Size
        identity = "$($disk.UniqueId)|$($disk.SerialNumber)"
        sector = $disk.LogicalSectorSize
        roots = $roots
        hidden = $hidden
        read_only = [bool]$disk.IsReadOnly
        complete = ($parts.Count -eq $disk.NumberOfPartitions)
    }
})
ConvertTo-Json -InputObject $items -Compress

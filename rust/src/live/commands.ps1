$mode=$env:X2_MODE
$arg=$env:X2_ARG
$system=[Environment]::SystemDirectory
function Connections {
    Get-NetIPConfiguration | Where-Object { $_.NetAdapter.Status -eq 'Up' -and ($_.IPv4DefaultGateway -or $_.IPv6DefaultGateway) }
}
switch ($mode) {
    'gateways' {
        foreach ($adapter in (Connections)) {
            $routers=@($adapter.IPv4DefaultGateway.NextHop,$adapter.IPv6DefaultGateway.NextHop) | Where-Object { $_ }
            Write-Output ('@'+$adapter.InterfaceIndex+' · '+$adapter.InterfaceAlias+' · '+($routers -join ', '))
        }
        'Добавьте @индекс после адреса и длительности, например 1.1.1.1 15 @3 для своего интервала. Без индекса шлюз выбирается по маршруту. @0 отключает сравнение.'
    }
    'resolve' {
        $watch=[Diagnostics.Stopwatch]::StartNew()
        $addresses=@([Net.Dns]::GetHostAddresses($arg) | ForEach-Object IPAddressToString)
        Write-Output ($arg+' · '+$watch.ElapsedMilliseconds+' мс · '+($addresses -join ', '))
        'Учитывается кэш Windows. Ответ DNS не подтверждает доступность сайта.'
    }
    'route' {
        $ips=@([Net.Dns]::GetHostAddresses($arg))
        $ip=$ips | Where-Object AddressFamily -eq InterNetwork | Select-Object -First 1
        if (!$ip) { $ip=$ips | Select-Object -First 1 }
        if (!$ip) { throw 'Не удалось определить адрес.' }
        $ping=[Net.NetworkInformation.Ping]::new()
        try {
            for ($ttl=1; $ttl -le 20; $ttl++) {
                $reply=$null
                try { $reply=$ping.Send($ip,800,[byte[]]::new(32),[Net.NetworkInformation.PingOptions]::new($ttl,$false)) } catch {}
                if (!$reply -or $reply.Status -notin @('Success','TtlExpired')) { Write-Output ($ttl.ToString()+'   *'); continue }
                Write-Output ($ttl.ToString()+'   '+$reply.Address.IPAddressToString)
                if ($reply.Status -eq 'Success') { break }
            }
        } finally { $ping.Dispose() }
        'Звёздочка означает, что промежуточный узел не ответил.'
    }
    'sites' {
        $urls=@('https://discord.com/','https://cdn.discordapp.com/','https://www.youtube.com/','https://i.ytimg.com/','https://www.google.com/','https://www.cloudflare.com/')
        foreach ($url in $urls) {
            $watch=[Diagnostics.Stopwatch]::StartNew()
            $request=[Net.WebRequest]::Create($url)
            $request.Proxy=$null
            $request.Timeout=7000
            $request.AllowAutoRedirect=$false
            $request.AddRange(0,1023)
            $response=$null
            try {
                try { $response=$request.GetResponse() } catch [Net.WebException] { $response=$_.Exception.Response }
                if ($null -eq $response) { Write-Output ($url+' · нет ответа'); continue }
                $code=[int]$response.StatusCode
                $ok=($code -ge 200 -and $code -lt 400) -or ($url -in @($urls[1],$urls[3]) -and $code -in @(403,404))
                $state=if ($ok) { 'есть ответ' } else { 'доступ ограничен' }
                Write-Output ($url+' · '+$state+' · HTTP '+$code+' · '+$watch.ElapsedMilliseconds+' мс')
            } finally { if ($response) { $response.Dispose() } }
        }
        'Проверены ответы HTTPS. Голос и видео проверьте отдельно в приложении.'
    }
    'dns' {
        foreach ($adapter in (Connections)) {
            $servers=@($adapter.DnsServer | ForEach-Object ServerAddresses)
            Write-Output ('Индекс '+$adapter.InterfaceIndex+' · '+$adapter.InterfaceAlias+' · '+($servers -join ', '))
        }
    }
    { $_ -in @('cloudflare','google','dhcp') } {
        $idx=[int]$arg
        $target=@(Connections | Where-Object InterfaceIndex -eq $idx)
        if ($target.Count -ne 1) { throw 'Нет активного подключения с таким индексом. Обновите список DNS.' }
        if ($mode -eq 'dhcp') {
            Set-DnsClientServerAddress -InterfaceIndex $idx -ResetServerAddresses
        } else {
            if ($mode -eq 'cloudflare') {
                $v4=@('1.1.1.1','1.0.0.1')
                $v6=@('2606:4700:4700::1111','2606:4700:4700::1001')
            } else {
                $v4=@('8.8.8.8','8.8.4.4')
                $v6=@('2001:4860:4860::8888','2001:4860:4860::8844')
            }
            $servers=@()
            if ($target[0].IPv4DefaultGateway) { $servers+=$v4 }
            if ($target[0].IPv6DefaultGateway) { $servers+=$v6 }
            if (!$servers.Count) { throw 'Нет подходящего шлюза.' }
            Set-DnsClientServerAddress -InterfaceIndex $idx -ServerAddresses $servers
        }
        try { Clear-DnsClientCache } catch { 'DNS изменён, но очистить кэш не удалось.' }
        Write-Output ('DNS для '+$target[0].InterfaceAlias+' · '+((Get-DnsClientServerAddress -InterfaceIndex $idx | ForEach-Object ServerAddresses) -join ', '))
    }
    'flush' { Clear-DnsClientCache; 'Кэш DNS очищен.' }
    'reset' {
        & (Join-Path $system 'netsh.exe') winsock reset | Out-Null
        $ws=$LASTEXITCODE
        & (Join-Path $system 'netsh.exe') int ip reset | Out-Null
        $ip=$LASTEXITCODE
        try { Clear-DnsClientCache } catch { 'Не удалось очистить кэш DNS.' }
        Write-Output ('Коды выполнения Windows · Winsock '+$ws+' · TCP/IP '+$ip+'. Ноль означает успешное завершение команды. Перезагрузите компьютер.')
        if ($ws -ne 0 -or $ip -ne 0) { throw 'Как минимум одна операция не выполнена полностью.' }
    }
    { $_ -in @('rates','minute') } {
        function Counters {
            foreach ($nic in [Net.NetworkInformation.NetworkInterface]::GetAllNetworkInterfaces()) {
                if ($nic.OperationalStatus -ne 'Up' -or $nic.NetworkInterfaceType -eq 'Loopback') { continue }
                try {
                    $s=$nic.GetIPStatistics()
                    [pscustomobject]@{ Id=$nic.Id; Name=$nic.Name; Rx=$s.BytesReceived; Tx=$s.BytesSent; Errors=($s.IncomingPacketsWithErrors+$s.OutgoingPacketsWithErrors) }
                } catch {}
            }
        }
        $clock=[Diagnostics.Stopwatch]::StartNew()
        $limit=if ($mode -eq 'minute') { 60 } else { 5 }
        $stats=@{}
        $previous=@{}
        for ($tick=0; $tick -le $limit; $tick++) {
            $wait=$tick*1000-$clock.ElapsedMilliseconds
            if ($wait -gt 0) { [Threading.Thread]::Sleep([int]$wait) }
            $snapshot=@{}
            foreach ($nic in (Counters)) { $snapshot[$nic.Id]=$nic }
            $now=$clock.Elapsed.TotalSeconds
            if (!$snapshot.Count -and !$tick) { throw 'Нет активных сетевых адаптеров.' }
            foreach ($nic in $snapshot.Values) {
                if (!$stats.ContainsKey($nic.Id)) {
                    $stats[$nic.Id]=@{ Name=$nic.Name; Time=0.0; Down=0.0; Up=0.0; PeakDown=0.0; PeakUp=0.0; Errors=0L; Resets=0 }
                }
                $row=$stats[$nic.Id]
                $old=$previous[$nic.Id]
                if (!$old) { continue }
                if ($nic.Rx -lt $old.Rx -or $nic.Tx -lt $old.Tx -or $nic.Errors -lt $old.Errors) {
                    $row.Resets++
                    continue
                }
                $elapsed=$now-$lastTime
                if ($elapsed -le 0) { continue }
                $down=($nic.Rx-$old.Rx)/1e6
                $up=($nic.Tx-$old.Tx)/1e6
                $row.Time+=$elapsed
                $row.Down+=$down
                $row.Up+=$up
                $row.PeakDown=[math]::Max($row.PeakDown, $down*8/$elapsed)
                $row.PeakUp=[math]::Max($row.PeakUp, $up*8/$elapsed)
                $row.Errors+=($nic.Errors-$old.Errors)
            }
            $previous=$snapshot
            $lastTime=$now
        }
        foreach ($row in ($stats.Values | Sort-Object Name)) {
            if ($row.Time -le 0) { Write-Output ($row.Name+' · счётчики сброшены или адаптер отключился'); continue }
            Write-Output ('{0} · {1:F1} с · приём {2:F2} МБ ({3:F2} Мбит/с, пик {4:F2}) · отдача {5:F2} МБ ({6:F2} Мбит/с, пик {7:F2}) · ошибки {8} · сбросы {9}' -f $row.Name,$row.Time,$row.Down,($row.Down*8/$row.Time),$row.PeakDown,$row.Up,($row.Up*8/$row.Time),$row.PeakUp,$row.Errors,$row.Resets)
        }
    }
}

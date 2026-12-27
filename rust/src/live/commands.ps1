$mode=$env:X2_MODE
$arg=$env:X2_ARG
$system=[Environment]::SystemDirectory
function Connections {
    Get-NetIPConfiguration | Where-Object { $_.NetAdapter.Status -eq 'Up' -and ($_.IPv4DefaultGateway -or $_.IPv6DefaultGateway) }
}
switch ($mode) {
    'resolve' {
        $watch=[Diagnostics.Stopwatch]::StartNew()
        $addresses=@([Net.Dns]::GetHostAddresses($arg) | ForEach-Object IPAddressToString)
        Write-Output ($arg+' · '+$watch.ElapsedMilliseconds+' мс · '+($addresses -join ', '))
        'Учитывается кэш Windows. Ответ DNS не подтверждает доступность сайта.'
    }
    'route' {
        $ip=[Net.Dns]::GetHostAddresses($arg) | Select-Object -First 1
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
        $baseline=@{}
        foreach ($nic in (Counters)) { $baseline[$nic.Id]=$nic }
        if (!$baseline.Count) { throw 'Нет активных сетевых адаптеров.' }
        $clock=[Diagnostics.Stopwatch]::StartNew()
        if ($mode -eq 'minute') { Start-Sleep -Seconds 60 } else { Start-Sleep -Seconds 5 }
        foreach ($nic in (Counters)) {
            $old=$baseline[$nic.Id]
            if (!$old -or $nic.Rx -lt $old.Rx -or $nic.Tx -lt $old.Tx) { Write-Output ($nic.Name+' · счётчики сброшены'); continue }
            $down=($nic.Rx-$old.Rx)/1e6
            $up=($nic.Tx-$old.Tx)/1e6
            $time=$clock.Elapsed.TotalSeconds
            Write-Output ('{0} · приём {1:F2} МБ ({2:F2} Мбит/с) · отдача {3:F2} МБ ({4:F2} Мбит/с) · ошибки {5}' -f $nic.Name,$down,($down*8/$time),$up,($up*8/$time),($nic.Errors-$old.Errors))
        }
    }
}

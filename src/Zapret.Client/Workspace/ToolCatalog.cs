namespace Zapret.Client.Workspace;

public enum ToolHost { Page, Classic, System, Live, Maintenance, Workspace }
public sealed record ToolEntry(string Id, string Title, string Category, ToolHost Host, string Keywords = "");

public static class ToolCatalog
{
    public const string Favorites = "Избранное", All = "Все";
    public static readonly IReadOnlyList<ToolEntry> Entries = Array.AsReadOnly<ToolEntry>([
        new("Home", "Обзор", "Клиент", ToolHost.Page, "главная подключение"),
        new("Tests", "Автоподбор", "Клиент", ToolHost.Page),
        new("Strategies", "Профили", "Клиент", ToolHost.Page),
        new("Diagnostics", "Диагностика подключения", "Клиент", ToolHost.Page),
        new("Settings", "Настройки", "Клиент", ToolHost.Page, "тема оформление автозапуск светлая тёмная трей"),
        new("Logs", "Журнал", "История", ToolHost.Page, "лог ошибки"),
        new("notifications", "Уведомления", "История", ToolHost.Workspace, "события история"),
        new("dashboard", "Настроить обзор", "Клиент", ToolHost.Workspace, "виджеты карточки"),
        new("compact", "Мини-окно", "Клиент", ToolHost.Workspace, "компактный режим поверх окон"),
        new("welcome", "Быстрая настройка", "Клиент", ToolHost.Workspace, "первый запуск"),
        new("updates", "Центр обновлений", "Клиент", ToolHost.Maintenance, "откат версия бета"),
        new("backups", "Резервные копии", "Клиент", ToolHost.Maintenance, "backup бэкап импорт экспорт списков восстановление"),
        new("pc-health", "Диагностика ПК", "Диагностика", ToolHost.System, "проверка компьютера батарея"),
        new("lag", "Почему лагает", "Диагностика", ToolHost.Live, "пинг лаги потери"),
        new("pc", "Сведения о ПК", "Оборудование", ToolHost.Classic, "характеристики процессор память видеокарта плата spd bios"),
        new("sensors", "Датчики и графики", "Оборудование", ToolHost.Classic, "температура перегрев вентиляторы частота мониторинг cpu gpu вольтаж"),
        new("drivers", "Драйверы", "Оборудование", ToolHost.System, "устройства"),
        new("network", "Диагностика сети и DNS", "Сеть", ToolHost.Classic, "интернет маршрут сброс"),
        new("stability", "Стабильность и джиттер", "Сеть", ToolHost.Live, "потери обрывы пинг задержка"),
        new("traffic", "Трафик адаптеров", "Сеть", ToolHost.Live, "программы интернет байты"),
        new("wifi", "Состояние Wi-Fi", "Сеть", ToolHost.Live, "вайфай wifi сигнал канал"),
        new("speed", "Скорость интернета", "Сеть", ToolHost.Live, "загрузка отдача speedtest спидтест"),
        new("smart", "Состояние дисков SMART", "Накопители", ToolHost.System, "ssd hdd износ здоровье"),
        new("disk", "Скорость диска", "Накопители", ToolHost.Classic, "тест ssd hdd benchmark"),
        new("space", "Занятое место", "Накопители", ToolHost.Classic, "большие файлы папки размер очистка"),
        new("startup-basic", "Программы при запуске", "Система", ToolHost.Classic, "автозагрузка"),
        new("startup", "Проверка автозагрузки", "Система", ToolHost.System, "задачи запуск"),
        new("timer", "Таймер выключения", "Система", ToolHost.Classic, "сон перезагрузка"),
        new("recovery", "Восстановление Windows", "Система", ToolHost.System, "ошибки dism sfc bsod синий экран"),
        new("software", "Программы и WinGet", "Программы", ToolHost.System, "обновить удалить приложения"),
        new("cleanup", "Временные файлы", "Очистка", ToolHost.System, "мусор кэш кеш"),
        new("duplicates", "Поиск дубликатов", "Очистка", ToolHost.System, "одинаковые копии файлы"),
        new("session", "Игровая сессия", "Игровые", ToolHost.Live, "кадры fps фпс presentmon"),
        new("keyboard", "Тест клавиатуры", "Игровые", ToolHost.Live, "клавиши"),
        new("mouse", "Тест мыши", "Игровые", ToolHost.Live, "клик частота"),
        new("screen", "Тест монитора", "Игровые", ToolHost.Live, "битые пиксели экран"),
        new("audio", "Тест звука", "Игровые", ToolHost.Live, "микрофон наушники стерео"),
        new("gamepad", "Тест геймпада", "Игровые", ToolHost.Live, "дрейф стики контроллер")
    ]);

    public static ToolEntry Get(string id) => Entries.First(x => x.Id == id);
    public static IEnumerable<ToolEntry> Search(string query, string category, IReadOnlyList<string> favorites)
    {
        static string Fold(string s) => s.ToLowerInvariant().Replace('ё', 'е').Replace("-", "");
        var words = Fold(query).Split(' ', StringSplitOptions.RemoveEmptyEntries);
        return Entries.Where(x => category == All || x.Category == category || category == Favorites && favorites.Contains(x.Id))
            .Where(x => words.All(Fold($"{x.Title} {x.Keywords} {x.Category} {x.Id}").Contains))
            .OrderByDescending(x => words.Length > 0 && Fold(x.Title).StartsWith(words[0], StringComparison.Ordinal))
            .ThenByDescending(x => favorites.Contains(x.Id));
    }
}
